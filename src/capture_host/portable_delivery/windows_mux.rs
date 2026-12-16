//! Native Windows audio muxing for finished Screenshots recordings.
//!
//! Remuxes the capture backend's H.264 MP4 without re-encoding and encodes the
//! bundle's PCM16 WAV as AAC with Media Foundation. Positive `audio_offset_ms`
//! delays audio with silence, negative trims the WAV start, and the track is
//! trimmed/padded to the movie. The WAV streams in bounded chunks, resampling
//! to 44.1/48 kHz because the inbox AAC encoder accepts only those rates.
//! The helper only writes `output`; the caller owns publishing it and falling
//! back to the WAV sidecar on error. No audio is played.

use std::collections::VecDeque;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::OnceLock;

use anyhow::{Context, anyhow, bail, ensure};
use hound::{SampleFormat, WavReader};
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler, WindowFunction};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaType, IMFSample, IMFSinkWriter, IMFSourceReader,
    MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, MF_MT_AAC_PAYLOAD_TYPE,
    MF_MT_ALL_SAMPLES_INDEPENDENT, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
    MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
    MF_MT_FRAME_RATE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SINK_WRITER_DISABLE_THROTTLING,
    MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READERF_ERROR, MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED, MF_TRANSCODE_CONTAINERTYPE,
    MF_VERSION, MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateAttributes, MFCreateMediaType,
    MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL, MFCreateSourceReaderFromURL,
    MFMediaType_Audio, MFMediaType_Video, MFSTARTUP_FULL, MFStartup,
    MFTranscodeContainerType_MPEG4, MFVideoFormat_H264,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::HSTRING;

const TICKS_PER_SECOND: u128 = 10_000_000;
const AUDIO_CHUNK_FRAMES: usize = 1024;
const RESAMPLE_CHUNK_FRAMES: usize = 1024;
const RESAMPLER_FLUSH_LIMIT: u32 = 64;
const AAC_BYTES_PER_SECOND: u32 = 16_000;
const AAC_PROFILE_LC: u32 = 0x29;
const MIN_SAMPLE_RATE: u32 = 4_000;
const MAX_SAMPLE_RATE: u32 = 192_000;
const MAX_AUDIO_OFFSET_MS: u64 = 24 * 60 * 60 * 1_000;
const MAX_MOVIE_DURATION_TICKS: i64 = 24 * 60 * 60 * 10_000_000;
const FALLBACK_FRAME_DURATION: i64 = 333_333;

/// Muxes `wav` into the H.264 `movie` at `output` as AAC audio, writing
/// `output` directly without publishing or deleting it on error.
pub(super) fn mux(
    movie: &Path,
    wav: &Path,
    output: &Path,
    audio_offset_ms: i64,
) -> anyhow::Result<()> {
    ensure!(!movie.as_os_str().is_empty(), "movie path is empty");
    ensure!(!wav.as_os_str().is_empty(), "audio path is empty");
    ensure!(!output.as_os_str().is_empty(), "output path is empty");
    ensure!(
        output != movie && output != wav,
        "output equals an input path"
    );
    ensure!(
        audio_offset_ms.unsigned_abs() <= MAX_AUDIO_OFFSET_MS,
        "audio offset is out of range"
    );
    // Balance S_OK/S_FALSE with CoUninitialize; leave an existing apartment
    // (RPC_E_CHANGED_MODE) alone and drop COM interfaces before this guard.
    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }
    let _com = ComGuard(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok());
    media_foundation_startup()?;
    mux_initialized(movie, wav, output, audio_offset_ms)
}

/// Initializes Media Foundation once for the process, like the capture backend.
fn media_foundation_startup() -> anyhow::Result<()> {
    static STARTED: OnceLock<Result<(), String>> = OnceLock::new();
    STARTED
        .get_or_init(|| {
            unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.map_err(|error| error.to_string())
        })
        .clone()
        .map_err(|error| anyhow!("Could not start Media Foundation: {error}"))
}

fn mux_initialized(
    movie: &Path,
    wav: &Path,
    output: &Path,
    audio_offset_ms: i64,
) -> anyhow::Result<()> {
    let audio = AudioPlan::open(wav, audio_offset_ms)?;
    let (reader, native_video) = open_movie_reader(movie)?;
    let default_video_duration = frame_duration(&native_video).unwrap_or(FALLBACK_FRAME_DURATION);
    let channels = u16::try_from(audio.channels).context("Audio channel count is out of range")?;
    let (writer, video_stream, audio_stream) =
        open_writer(output, &native_video, audio.rate, channels)?;
    let mut audio = AudioEmitter::new(audio, audio_stream);
    let movie_end = copy_video(
        &reader,
        &writer,
        video_stream,
        default_video_duration,
        &mut audio,
    )?;
    audio.emit_until(&writer, movie_end)?;
    unsafe { writer.Finalize() }.context("Could not finish the muxed movie")?;
    Ok(())
}

fn open_movie_reader(movie: &Path) -> anyhow::Result<(IMFSourceReader, IMFMediaType)> {
    let mut attributes: Option<IMFAttributes> = None;
    unsafe { MFCreateAttributes(&mut attributes, 0) }
        .context("Could not create reader attributes")?;
    let attributes = attributes.context("Could not create reader attributes")?;
    let url = HSTRING::from(movie.as_os_str());
    let reader = unsafe { MFCreateSourceReaderFromURL(&url, &attributes) }
        .with_context(|| format!("Could not open movie {}", movie.display()))?;
    let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    unsafe {
        reader
            .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
            .context("Could not disable movie audio or metadata streams")?;
        reader
            .SetStreamSelection(stream, true)
            .context("Could not select the movie video stream")?;
    }
    let native = unsafe { reader.GetNativeMediaType(stream, 0) }
        .context("Could not read the movie video format")?;
    let major =
        unsafe { native.GetGUID(&MF_MT_MAJOR_TYPE) }.context("Could not read the movie format")?;
    ensure!(major == MFMediaType_Video, "movie has no video track");
    let subtype =
        unsafe { native.GetGUID(&MF_MT_SUBTYPE) }.context("Could not read the movie codec")?;
    ensure!(subtype == MFVideoFormat_H264, "movie is not H.264");
    unsafe { reader.SetCurrentMediaType(stream, None, &native) }
        .context("Could not configure compressed video reading")?;
    Ok((reader, native))
}

fn frame_duration(media: &IMFMediaType) -> Option<i64> {
    let packed = unsafe { media.GetUINT64(&MF_MT_FRAME_RATE) }.ok()?;
    let numerator = (packed >> 32) as u32;
    let denominator = packed as u32;
    if numerator == 0 || denominator == 0 {
        return None;
    }
    let ticks = (TICKS_PER_SECOND * u128::from(denominator)) / u128::from(numerator);
    i64::try_from(ticks.max(1)).ok()
}

fn open_writer(
    output: &Path,
    native_video: &IMFMediaType,
    audio_rate: u32,
    audio_channels: u16,
) -> anyhow::Result<(IMFSinkWriter, u32, u32)> {
    let mut attributes: Option<IMFAttributes> = None;
    unsafe { MFCreateAttributes(&mut attributes, 2) }
        .context("Could not create writer attributes")?;
    let attributes = attributes.context("Could not create writer attributes")?;
    unsafe {
        attributes
            .SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)
            .context("Could not configure sink writer throttling")?;
        // The caller's partial path may not end in .mp4, so name the container.
        attributes
            .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)
            .context("Could not configure the MP4 container")?;
    }
    let url = HSTRING::from(output.as_os_str());
    let writer = unsafe { MFCreateSinkWriterFromURL(&url, None, &attributes) }
        .with_context(|| format!("Could not create movie file {}", output.display()))?;
    let video_out = copy_media_type(native_video).context("Could not copy video output format")?;
    let video_in = copy_media_type(native_video).context("Could not copy video input format")?;
    let video_stream =
        unsafe { writer.AddStream(&video_out) }.context("Could not add video stream")?;
    let audio_out = audio_output_type(audio_rate, audio_channels)?;
    let audio_stream =
        unsafe { writer.AddStream(&audio_out) }.context("Could not add AAC audio stream")?;
    let audio_in = audio_input_type(audio_rate, audio_channels)?;
    unsafe {
        writer
            .SetInputMediaType(video_stream, &video_in, None::<&IMFAttributes>)
            .context("Could not configure H.264 passthrough")?;
        writer
            .SetInputMediaType(audio_stream, &audio_in, None::<&IMFAttributes>)
            .context("Could not configure PCM audio input")?;
        writer
            .BeginWriting()
            .context("Could not begin writing movie")?;
    }
    Ok((writer, video_stream, audio_stream))
}

fn copy_media_type(source: &IMFMediaType) -> anyhow::Result<IMFMediaType> {
    let copy = unsafe { MFCreateMediaType() }.context("Could not create media type")?;
    unsafe { source.CopyAllItems(&copy) }.context("Could not copy media type attributes")?;
    Ok(copy)
}

fn audio_output_type(rate: u32, channels: u16) -> anyhow::Result<IMFMediaType> {
    let media = unsafe { MFCreateMediaType() }.context("Could not create audio output type")?;
    let channels = u32::from(channels);
    unsafe {
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        media.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
        media.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        media.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
        media.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
        media.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, AAC_BYTES_PER_SECOND)?;
        media.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
        media.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, AAC_PROFILE_LC)?;
    }
    Ok(media)
}

fn audio_input_type(rate: u32, channels: u16) -> anyhow::Result<IMFMediaType> {
    let media = unsafe { MFCreateMediaType() }.context("Could not create audio input type")?;
    let channels = u32::from(channels);
    let avg_bytes = rate
        .checked_mul(channels)
        .and_then(|value| value.checked_mul(2))
        .context("Audio byte rate is out of range")?;
    unsafe {
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        media.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        media.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        media.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
        media.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
        media.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, channels * 2)?;
        media.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, avg_bytes)?;
        media.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
    }
    Ok(media)
}

struct AudioPlan {
    content: WavContent,
    channels: usize,
    rate: u32,
    delay_frames: u64,
}

impl AudioPlan {
    fn open(wav: &Path, offset_ms: i64) -> anyhow::Result<Self> {
        let mut reader = WavReader::open(wav)
            .with_context(|| format!("Could not open WAV {}", wav.display()))?;
        let spec = reader.spec();
        ensure!(
            spec.sample_format == SampleFormat::Int && spec.bits_per_sample == 16,
            "WAV must be 16-bit PCM"
        );
        ensure!(
            spec.channels == 1 || spec.channels == 2,
            "WAV must have one or two channels"
        );
        ensure!(
            (MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&spec.sample_rate),
            "WAV sample rate is not supported"
        );
        let channels = usize::from(spec.channels);
        let source_rate = spec.sample_rate;
        let target_rate = aac_sample_rate(source_rate);
        let total_source_frames = u64::from(reader.duration());
        ensure!(total_source_frames > 0, "WAV has no audio samples");
        let (delay_frames, trim_frames) = if offset_ms >= 0 {
            (frames_for_ms(offset_ms.unsigned_abs(), target_rate), 0u64)
        } else {
            (0u64, frames_for_ms(offset_ms.unsigned_abs(), source_rate))
        };
        ensure!(
            trim_frames < total_source_frames,
            "Audio offset trims the entire WAV"
        );
        if trim_frames > 0 {
            let position = u32::try_from(trim_frames).context("WAV trim offset is out of range")?;
            reader
                .seek(position)
                .with_context(|| format!("Could not seek WAV {}", wav.display()))?;
        }
        let remaining_source_frames = total_source_frames - trim_frames;
        let content_frames = if target_rate == source_rate {
            remaining_source_frames
        } else {
            let resampled = u128::from(remaining_source_frames) * u128::from(target_rate)
                / u128::from(source_rate);
            u64::try_from(resampled).unwrap_or(u64::MAX)
        };
        ensure!(content_frames > 0, "WAV has no audio after resampling");
        let resampler: Option<Fft<f32>> = if target_rate == source_rate {
            None
        } else {
            Some(
                Fft::new_custom(
                    source_rate as usize,
                    target_rate as usize,
                    RESAMPLE_CHUNK_FRAMES,
                    1,
                    channels,
                    WindowFunction::BlackmanHarris2,
                    FixedSync::Input,
                )
                .map_err(|error| anyhow!("Could not create the audio resampler: {error}"))?,
            )
        };
        let delay_remaining = resampler
            .as_ref()
            .map_or(0, |resampler| resampler.output_delay());
        Ok(Self {
            content: WavContent {
                reader,
                channels,
                source_frames_left: remaining_source_frames,
                content_frames,
                resampler,
                delay_remaining,
                produced_frames: 0,
                delivered_frames: 0,
                ready: VecDeque::new(),
                flush_attempts: 0,
            },
            channels,
            rate: target_rate,
            delay_frames,
        })
    }
}

/// A 16 kHz (or other unsupported-rate) WAV is resampled because the inbox
/// Media Foundation AAC encoder accepts only 44.1 and 48 kHz.
fn aac_sample_rate(source_rate: u32) -> u32 {
    if source_rate == 44_100 || source_rate == 48_000 {
        source_rate
    } else if (source_rate >= 11_025 && 44_100u32.is_multiple_of(source_rate))
        || (source_rate != 0 && source_rate.is_multiple_of(44_100))
    {
        44_100
    } else {
        48_000
    }
}

fn frames_for_ms(ms: u64, rate: u32) -> u64 {
    let scaled = u128::from(ms) * u128::from(rate) + 500;
    u64::try_from(scaled / 1_000).unwrap_or(u64::MAX)
}

fn sample_time(frame: u64, rate: u32) -> anyhow::Result<i64> {
    let ticks = u128::from(frame) * TICKS_PER_SECOND / u128::from(rate);
    i64::try_from(ticks).context("Audio timestamp is out of range")
}

fn frames_until(limit_100ns: u64, rate: u32) -> u64 {
    let frames = u128::from(limit_100ns) * u128::from(rate) / TICKS_PER_SECOND;
    u64::try_from(frames).unwrap_or(u64::MAX)
}

fn pcm16(value: f32) -> i16 {
    let scaled = (value * 32768.0).round();
    if scaled.is_nan() {
        0
    } else {
        scaled.clamp(-32768.0, 32767.0) as i16
    }
}

struct WavContent {
    reader: WavReader<BufReader<File>>,
    channels: usize,
    source_frames_left: u64,
    content_frames: u64,
    resampler: Option<Fft<f32>>,
    delay_remaining: usize,
    produced_frames: u64,
    delivered_frames: u64,
    ready: VecDeque<i16>,
    flush_attempts: u32,
}

impl WavContent {
    fn read_exact_frames(&mut self, dest: &mut [i16], frames: usize) -> anyhow::Result<()> {
        ensure!(frames > 0, "Audio chunk is empty");
        ensure!(
            dest.len() == frames * self.channels,
            "Audio chunk buffer size mismatch"
        );
        ensure!(
            self.delivered_frames.saturating_add(frames as u64) <= self.content_frames,
            "Requested audio past the end of the WAV"
        );
        if self.resampler.is_some() {
            self.read_resampled(dest, frames)?;
        } else {
            self.read_source(dest, frames)?;
        }
        self.delivered_frames += frames as u64;
        Ok(())
    }

    fn read_source(&mut self, dest: &mut [i16], frames: usize) -> anyhow::Result<()> {
        ensure!(
            self.source_frames_left >= frames as u64,
            "WAV ended before its declared duration"
        );
        {
            let mut samples = self.reader.samples::<i16>();
            let mut read = 0usize;
            while read < dest.len() {
                match samples.next() {
                    Some(Ok(sample)) => {
                        dest[read] = sample;
                        read += 1;
                    }
                    Some(Err(error)) => bail!("Could not read WAV samples: {error}"),
                    None => bail!("WAV ended before its declared duration"),
                }
            }
        }
        self.source_frames_left -= frames as u64;
        Ok(())
    }

    fn read_resampled(&mut self, dest: &mut [i16], frames: usize) -> anyhow::Result<()> {
        let total = frames * self.channels;
        let mut offset = 0usize;
        while offset < total {
            if self.ready.is_empty() {
                self.produce_resampled()?;
            }
            if self.ready.is_empty() {
                dest[offset..].fill(0);
                break;
            }
            let take = (total - offset).min(self.ready.len());
            for slot in &mut dest[offset..offset + take] {
                if let Some(sample) = self.ready.pop_front() {
                    *slot = sample;
                }
            }
            offset += take;
        }
        Ok(())
    }

    fn produce_resampled(&mut self) -> anyhow::Result<()> {
        loop {
            if !self.ready.is_empty() || self.produced_frames >= self.content_frames {
                return Ok(());
            }
            let channels = self.channels;
            let output = if self.source_frames_left > 0 {
                let frames = self.source_frames_left.min(RESAMPLE_CHUNK_FRAMES as u64) as usize;
                let mut raw = vec![0i16; frames * channels];
                self.read_source(&mut raw, frames)?;
                let input: Vec<f32> = raw
                    .into_iter()
                    .map(|sample| f32::from(sample) / 32768.0)
                    .collect();
                let adapter = InterleavedSlice::new(&input, channels, frames)
                    .map_err(|error| anyhow!("Could not wrap resampler input: {error}"))?;
                let indexing = (frames < RESAMPLE_CHUNK_FRAMES).then(|| Indexing {
                    partial_len: Some(frames),
                    ..Indexing::default()
                });
                let resampler = self.resampler.as_mut().context("Missing resampler")?;
                resampler
                    .process(&adapter, indexing.as_ref())
                    .map_err(|error| anyhow!("Could not resample WAV audio: {error}"))?
                    .take_data()
            } else {
                if self.flush_attempts >= RESAMPLER_FLUSH_LIMIT {
                    return Ok(());
                }
                self.flush_attempts += 1;
                let empty: &[f32] = &[];
                let adapter = InterleavedSlice::new(empty, channels, 0)
                    .map_err(|error| anyhow!("Could not prepare resampler flush: {error}"))?;
                let indexing = Indexing {
                    partial_len: Some(0),
                    ..Indexing::default()
                };
                let resampler = self.resampler.as_mut().context("Missing resampler")?;
                resampler
                    .process(&adapter, Some(&indexing))
                    .map_err(|error| anyhow!("Could not flush WAV audio: {error}"))?
                    .take_data()
            };
            let output_frames = output.len() / channels;
            if output_frames == 0 {
                continue;
            }
            let skip = self.delay_remaining.min(output_frames);
            self.delay_remaining -= skip;
            let valid_frames = output_frames - skip;
            let room = self.content_frames.saturating_sub(self.produced_frames);
            let take_frames = (valid_frames as u64).min(room) as usize;
            for frame in skip..skip + take_frames {
                for channel in 0..channels {
                    let value = output[frame * channels + channel];
                    self.ready.push_back(pcm16(value));
                }
            }
            self.produced_frames += take_frames as u64;
        }
    }
}

struct AudioEmitter {
    content: WavContent,
    channels: usize,
    rate: u32,
    stream: u32,
    delay_frames: u64,
    emitted_frames: u64,
    content_consumed: u64,
}

impl AudioEmitter {
    fn new(plan: AudioPlan, stream: u32) -> Self {
        let AudioPlan {
            content,
            channels,
            rate,
            delay_frames,
        } = plan;
        Self {
            content,
            channels,
            rate,
            stream,
            delay_frames,
            emitted_frames: 0,
            content_consumed: 0,
        }
    }

    fn emit_until(&mut self, writer: &IMFSinkWriter, limit_100ns: u64) -> anyhow::Result<()> {
        let mut target_frames = frames_until(limit_100ns, self.rate);
        if limit_100ns > 0 && target_frames == 0 {
            target_frames = 1;
        }
        while self.emitted_frames < target_frames {
            let remaining = target_frames - self.emitted_frames;
            let frames = remaining.min(AUDIO_CHUNK_FRAMES as u64) as usize;
            self.write_chunk(writer, frames)?;
        }
        Ok(())
    }

    fn write_chunk(&mut self, writer: &IMFSinkWriter, frames: usize) -> anyhow::Result<()> {
        ensure!(frames > 0, "Audio chunk is empty");
        let channels = self.channels;
        let mut samples = vec![0i16; frames * channels];
        let mut written = 0usize;
        while written < frames {
            let timeline = self.emitted_frames + written as u64;
            if timeline < self.delay_frames {
                let want = (frames - written) as u64;
                let silence = want.min(self.delay_frames - timeline) as usize;
                written += silence;
                continue;
            }
            let remaining_content = self
                .content
                .content_frames
                .saturating_sub(self.content_consumed);
            if remaining_content == 0 {
                break;
            }
            let available = frames - written;
            let take = available.min(usize::try_from(remaining_content).unwrap_or(usize::MAX));
            let start = written * channels;
            let end = start + take * channels;
            self.content
                .read_exact_frames(&mut samples[start..end], take)?;
            self.content_consumed += take as u64;
            written += take;
        }
        let start_time = sample_time(self.emitted_frames, self.rate)?;
        let next_frame = self
            .emitted_frames
            .checked_add(frames as u64)
            .context("Audio frame count is out of range")?;
        let end_time = sample_time(next_frame, self.rate)?;
        let duration = end_time - start_time;
        ensure!(duration > 0, "Audio sample duration is not positive");
        self.write_pcm(writer, &samples, start_time, duration)?;
        self.emitted_frames = next_frame;
        Ok(())
    }

    fn write_pcm(
        &self,
        writer: &IMFSinkWriter,
        samples: &[i16],
        time: i64,
        duration: i64,
    ) -> anyhow::Result<()> {
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for sample in samples {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        let length = u32::try_from(bytes.len()).context("Audio chunk is too large")?;
        let buffer =
            unsafe { MFCreateMemoryBuffer(length) }.context("Could not create audio buffer")?;
        unsafe {
            let mut data: *mut u8 = std::ptr::null_mut();
            buffer
                .Lock(&mut data, None, None)
                .context("Could not lock audio buffer")?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
            buffer.Unlock().context("Could not unlock audio buffer")?;
            buffer
                .SetCurrentLength(length)
                .context("Could not size audio buffer")?;
        }
        let sample = unsafe { MFCreateSample() }.context("Could not create audio sample")?;
        unsafe {
            sample
                .AddBuffer(&buffer)
                .context("Could not attach audio buffer")?;
            sample
                .SetSampleTime(time)
                .context("Could not set audio timestamp")?;
            sample
                .SetSampleDuration(duration)
                .context("Could not set audio duration")?;
        }
        unsafe { writer.WriteSample(self.stream, &sample) }
            .context("Could not write AAC audio sample")?;
        Ok(())
    }
}

struct PendingVideo {
    sample: IMFSample,
    time: i64,
    duration: Option<i64>,
}

struct VideoProgress {
    last_duration: i64,
    end: i64,
    frames: u64,
}

fn copy_video(
    reader: &IMFSourceReader,
    writer: &IMFSinkWriter,
    video_stream: u32,
    default_duration: i64,
    audio: &mut AudioEmitter,
) -> anyhow::Result<u64> {
    let mut pending: Option<PendingVideo> = None;
    let mut progress = VideoProgress {
        last_duration: default_duration.max(1),
        end: 0,
        frames: 0,
    };
    let mut empty_reads = 0u32;
    loop {
        let mut flags = 0u32;
        let mut time = 0i64;
        let mut sample: Option<IMFSample> = None;
        unsafe {
            reader.ReadSample(
                video_stream,
                0,
                None,
                Some(&mut flags as *mut u32),
                Some(&mut time as *mut i64),
                Some(&mut sample as *mut Option<IMFSample>),
            )
        }
        .context("Could not read movie video sample")?;
        if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
            bail!("Media Foundation reported an error while reading the movie");
        }
        if flags
            & (MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32
                | MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED.0 as u32)
            != 0
        {
            bail!("Movie video format changed while muxing");
        }
        let end_of_stream = flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
        if let Some(current) = sample.take() {
            empty_reads = 0;
            let duration = unsafe { current.GetSampleDuration() }
                .ok()
                .filter(|duration| *duration > 0);
            let next = PendingVideo {
                sample: current,
                time,
                duration,
            };
            if let Some(previous) = pending.replace(next) {
                flush_video_sample(
                    writer,
                    video_stream,
                    previous,
                    Some(time),
                    &mut progress,
                    audio,
                )?;
            }
        } else if !end_of_stream {
            empty_reads = empty_reads.saturating_add(1);
            ensure!(
                empty_reads <= 100_000,
                "Movie reader stopped producing video samples"
            );
        }
        if end_of_stream {
            break;
        }
    }
    if let Some(previous) = pending.take() {
        flush_video_sample(writer, video_stream, previous, None, &mut progress, audio)?;
    }
    ensure!(progress.frames > 0, "Movie has no H.264 video samples");
    ensure!(progress.end > 0, "Movie has no duration");
    ensure!(
        progress.end <= MAX_MOVIE_DURATION_TICKS,
        "Movie is longer than 24 hours"
    );
    u64::try_from(progress.end).context("Movie duration is out of range")
}

fn flush_video_sample(
    writer: &IMFSinkWriter,
    video_stream: u32,
    pending: PendingVideo,
    next_time: Option<i64>,
    progress: &mut VideoProgress,
    audio: &mut AudioEmitter,
) -> anyhow::Result<()> {
    ensure!(
        pending.time <= MAX_MOVIE_DURATION_TICKS,
        "Movie timestamp is out of range"
    );
    let duration = match pending.duration {
        Some(duration) => duration,
        None => next_time
            .filter(|next| *next > pending.time)
            .and_then(|next| next.checked_sub(pending.time))
            .unwrap_or(progress.last_duration),
    }
    .max(1);
    progress.last_duration = duration;
    let end = pending
        .time
        .checked_add(duration)
        .context("Movie timestamp overflow")?;
    ensure!(
        end <= MAX_MOVIE_DURATION_TICKS,
        "Movie is longer than 24 hours"
    );
    let pacing = u64::try_from(pending.time.max(0)).context("Movie timestamp is negative")?;
    audio.emit_until(writer, pacing)?;
    unsafe {
        pending
            .sample
            .SetSampleTime(pending.time)
            .context("Could not set video timestamp")?;
        pending
            .sample
            .SetSampleDuration(duration)
            .context("Could not set video duration")?;
        writer
            .WriteSample(video_stream, &pending.sample)
            .context("Could not write movie video sample")?;
    }
    progress.end = progress.end.max(end);
    progress.frames += 1;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_round_to_audio_frames() {
        assert_eq!(frames_for_ms(0, 48_000), 0);
        assert_eq!(frames_for_ms(1_000, 48_000), 48_000);
        assert_eq!(frames_for_ms(1_000, 44_100), 44_100);
        assert_eq!(frames_for_ms(10, 16_000), 160);
        assert_eq!(frames_for_ms(1, 44_100), 44);
        assert_eq!(frames_for_ms(2, 44_100), 88);
        assert_eq!(frames_for_ms(5, 44_100), 221);
    }

    #[test]
    fn audio_rates_fit_the_aac_encoder() {
        assert_eq!(aac_sample_rate(48_000), 48_000);
        assert_eq!(aac_sample_rate(44_100), 44_100);
        assert_eq!(aac_sample_rate(16_000), 48_000);
        assert_eq!(aac_sample_rate(22_050), 44_100);
        assert_eq!(aac_sample_rate(11_025), 44_100);
        assert_eq!(aac_sample_rate(0), 48_000);
    }

    #[test]
    fn cumulative_sample_times_preserve_long_term_timing() {
        assert_eq!(sample_time(0, 48_000).unwrap(), 0);
        assert_eq!(sample_time(48_000, 48_000).unwrap(), 10_000_000);
        assert_eq!(sample_time(44_100, 44_100).unwrap(), 10_000_000);
        assert_eq!(sample_time(24_000, 48_000).unwrap(), 5_000_000);
        assert_eq!(frames_until(5_000_000, 48_000), 24_000);
    }
}
