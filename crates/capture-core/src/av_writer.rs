//! A small `AVAssetWriter` wrapper: AAC audio files from PCM sample buffers, H.264 and HEVC
//! movies from screen frames, and (in tests) H.264 MP4 fixtures from BGRA pixel buffers. Every
//! file is written with its header first, so it streams as it is.

use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_av_foundation::{
    AVAssetWriter, AVAssetWriterInput, AVAssetWriterStatus, AVFileType, AVFileTypeMPEG4,
    AVMediaTypeAudio, AVMediaTypeVideo, AVVideoAllowFrameReorderingKey, AVVideoCodecKey,
    AVVideoCodecTypeH264, AVVideoCodecTypeHEVC, AVVideoColorPrimaries_ITU_R_709_2,
    AVVideoColorPrimariesKey, AVVideoColorPropertiesKey, AVVideoCompressionPropertiesKey,
    AVVideoEncoderSpecificationKey, AVVideoExpectedSourceFrameRateKey, AVVideoHeightKey,
    AVVideoMaxKeyFrameIntervalDurationKey, AVVideoProfileLevelH264HighAutoLevel,
    AVVideoProfileLevelKey, AVVideoQualityKey, AVVideoTransferFunction_ITU_R_709_2,
    AVVideoTransferFunctionKey, AVVideoWidthKey, AVVideoYCbCrMatrix_ITU_R_709_2,
    AVVideoYCbCrMatrixKey,
};
use objc2_avf_audio::{AVEncoderBitRateKey, AVFormatIDKey, AVNumberOfChannelsKey, AVSampleRateKey};
use objc2_core_audio_types::kAudioFormatMPEG4AAC;
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSURL};

pub(crate) const AUDIO_SAMPLE_RATE: u32 = 48_000;
pub(crate) const AUDIO_CHANNELS: u32 = 2;
const AAC_BIT_RATE: u32 = 192_000;
/// A trim without re-encoding starts at the keyframe before its cut, so they come often enough
/// to cut close; on a busy screen 2 s costs about 5% over 5 s, and a still one only gets them
/// when it changes.
const KEYFRAME_SECONDS: f64 = 2.0;
/// Every frame time at up to 120 fps, to a sixtieth of a millisecond.
const VIDEO_TIMESCALE: i32 = 60_000;
/// The rate ceiling of a one-megapixel screen movie at [`crate::HEVC_QUALITY`], in bits a
/// second. It grows with the square root of the pixels: 16 Mbit/s at 2560×1440 and 24 Mbit/s at
/// 3840×2160.
const PEAK_BITS_PER_ROOT_MEGAPIXEL: f64 = 8_330_000.0;
/// No picture's ceiling is under or over these, whatever its size and quality.
const PEAK_BITS: (f64, f64) = (1_500_000.0, 40_000_000.0);

/// The codec a screen movie is encoded with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScreenCodec {
    /// `hvc1`, Main profile.
    Hevc,
    /// `avc1`, High profile.
    H264,
}

/// The most bits a second a `width`×`height` screen movie spends at `quality` (0 to 1).
///
/// Constant quality alone has no ceiling: a terminal scrolling at 2452×1326 took 27 Mbit/s, 45
/// times a still screen's rate. VideoToolbox's hardware encoders take a ceiling
/// (`DataRateLimits`) in place of constant quality, not beside it: measured on an M5 Max at
/// 1920×1080 with a 12 Mbit/s ceiling, H.264 wrote the same bytes at quality 0.3, 0.5 and 0.7.
/// So the ceiling is what `quality` sets. Under it, dense H.264 text at rest and scrolling
/// four pixels a frame kept constant quality's luma PSNR (39.1 dB and 38.3 dB against 39.0 dB
/// and 39.1 dB; HEVC 37.3 dB and 35.9 dB against 39.2 dB and 38.6 dB) in fewer bytes. A page a
/// second of scrolling is what the ceiling holds back: 8 Mbit/s where constant quality took 28,
/// soft while it moves (17 dB) and sharp again a second and a half after it rests.
pub(crate) fn peak_bit_rate(width: u32, height: u32, quality: f64) -> u32 {
    let megapixels = f64::from(width) * f64::from(height) / 1_000_000.0;
    let share = (quality / crate::HEVC_QUALITY).powi(2).clamp(0.2, 1.0);
    let bits = PEAK_BITS_PER_ROOT_MEGAPIXEL * megapixels.sqrt() * share;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        bits.clamp(PEAK_BITS.0, PEAK_BITS.1).round() as u32
    }
}

/// How [`AvWriter::screen_with`] differs from a recording's writer, for the tests that measure
/// what the ceiling does on the hardware encoder.
#[derive(Clone, Copy)]
pub(crate) struct Encoding {
    /// The rate ceiling in bits a second; none encodes at constant quality alone.
    pub(crate) peak_bits: Option<u32>,
    /// Refuses the software encoders instead of falling back to them.
    pub(crate) hardware_only: bool,
}

pub(crate) struct AvWriter {
    writer: Retained<AVAssetWriter>,
    audio: Option<Retained<AVAssetWriterInput>>,
    /// Screen frames, for [`Self::screen`].
    screen: Option<Retained<AVAssetWriterInput>>,
    #[cfg(test)]
    video: Option<(
        Retained<AVAssetWriterInput>,
        Retained<objc2_av_foundation::AVAssetWriterInputPixelBufferAdaptor>,
    )>,
}

// SAFETY: `AVAssetWriter` and its inputs may be used from any thread as long as calls are not
// concurrent. Every owner serializes access (a `Mutex` or a single thread).
unsafe impl Send for AvWriter {}

impl AvWriter {
    // Callers include long-lived Rust workers without an AppKit pool. Drain
    // AVFoundation temporaries at each operation; retained writer/input
    // fields alone do not release autoreleased owners of encoder surfaces.
    /// A writer with one AAC input at 48 kHz stereo. `realtime` marks the input as fed live.
    pub(crate) fn audio(
        path: &Path,
        file_type: &AVFileType,
        realtime: bool,
    ) -> Result<Self, String> {
        objc2::rc::autoreleasepool(|_| {
            let writer = create(path, file_type)?;
            let audio = add_aac_input(&writer, realtime)?;
            Ok(Self {
                writer,
                audio: Some(audio),
                screen: None,
                #[cfg(test)]
                video: None,
            })
        })
    }

    /// A writer with one hardware `codec` input for `width`×`height` screen frames arriving at
    /// up to `fps`, at `quality` (0 to 1; [`crate::HEVC_QUALITY`] is sized for crisp Retina
    /// text) under [`peak_bit_rate`]'s ceiling, with Rec. 709 tags, no frame reordering, and a
    /// keyframe at least every 2 s.
    pub(crate) fn screen(
        path: &Path,
        codec: ScreenCodec,
        (width, height): (u32, u32),
        fps: u32,
        quality: f64,
    ) -> Result<Self, String> {
        let encoding = Encoding {
            peak_bits: Some(peak_bit_rate(width, height, quality)),
            hardware_only: false,
        };
        Self::screen_with(path, codec, (width, height), fps, quality, encoding)
    }

    pub(crate) fn screen_with(
        path: &Path,
        codec: ScreenCodec,
        size: (u32, u32),
        fps: u32,
        quality: f64,
        encoding: Encoding,
    ) -> Result<Self, String> {
        objc2::rc::autoreleasepool(|_| {
            // SAFETY: An immutable framework constant.
            let file_type = unsafe { AVFileTypeMPEG4 }.ok_or("AVFileTypeMPEG4 is unavailable")?;
            let writer = create(path, file_type)?;
            let input = add_screen_input(&writer, codec, size, fps, quality, encoding)?;
            Ok(Self {
                writer,
                audio: None,
                screen: Some(input),
                #[cfg(test)]
                video: None,
            })
        })
    }

    /// Appends one screen frame. Returns `Ok(false)` when the encoder was not ready and the
    /// frame was dropped.
    pub(crate) fn append_video(&self, sample: &CMSampleBuffer) -> Result<bool, String> {
        objc2::rc::autoreleasepool(|_| {
            let input = self.screen.as_ref().ok_or("no video input")?;
            if !self.is_writing() {
                return Err(self.message("append video"));
            }
            // SAFETY: The input belongs to this writer and calls are serialized by the owner.
            if !unsafe { input.isReadyForMoreMediaData() } {
                return Ok(false);
            }
            // SAFETY: As above; the sample buffer is a live, retained screen frame.
            if unsafe { input.appendSampleBuffer(sample) } {
                Ok(true)
            } else {
                Err(self.message("append video"))
            }
        })
    }

    /// Whether the video input is currently ready to accept a sample buffer.
    pub(crate) fn is_video_ready(&self) -> bool {
        let Some(input) = self.screen.as_ref() else {
            return false;
        };
        // SAFETY: The input belongs to this writer and calls are serialized by the owner.
        self.is_writing() && unsafe { input.isReadyForMoreMediaData() }
    }

    /// Starts the underlying `AVAssetWriter` without opening a session yet.
    pub(crate) fn start_writing(&self) -> Result<(), String> {
        objc2::rc::autoreleasepool(|_| {
            // SAFETY: Configuration is complete and writing starts exactly once.
            if !unsafe { self.writer.startWriting() } {
                return Err(self.message("start writing"));
            }
            Ok(())
        })
    }

    /// Opens the writing session at `at`. Call once after [`Self::start_writing`].
    pub(crate) fn start_session(&self, at: CMTime) {
        objc2::rc::autoreleasepool(|_| {
            // SAFETY: Writing started; `at` is a numeric time.
            unsafe { self.writer.startSessionAtSourceTime(at) };
        });
    }

    /// Starts writing with the session beginning at `at`.
    pub(crate) fn start(&self, at: CMTime) -> Result<(), String> {
        self.start_writing()?;
        self.start_session(at);
        Ok(())
    }

    /// Appends one audio sample buffer. Returns `Ok(false)` when the input was not ready and the
    /// buffer was dropped.
    pub(crate) fn append_audio(&self, sample: &CMSampleBuffer) -> Result<bool, String> {
        objc2::rc::autoreleasepool(|_| {
            let input = self.audio.as_ref().ok_or("no audio input")?;
            if !self.is_writing() {
                return Err(self.message("append audio"));
            }
            // SAFETY: The input belongs to this writer and calls are serialized by the owner.
            if !unsafe { input.isReadyForMoreMediaData() } {
                return Ok(false);
            }
            // SAFETY: As above; the sample buffer is a live, retained PCM buffer.
            if unsafe { input.appendSampleBuffer(sample) } {
                Ok(true)
            } else {
                Err(self.message("append audio"))
            }
        })
    }

    pub(crate) fn is_writing(&self) -> bool {
        // SAFETY: Status is a thread-safe property.
        unsafe { self.writer.status() == AVAssetWriterStatus::Writing }
    }

    /// Marks every input finished, optionally ends the session at `end`, and waits up to
    /// `timeout` for the file to close.
    pub(crate) fn finish(self, end: Option<CMTime>, timeout: Duration) -> Result<(), String> {
        objc2::rc::autoreleasepool(move |_| {
            if !self.is_writing() {
                return Err(self.message("finish writing"));
            }
            // SAFETY: All appends returned; inputs are finished once.
            unsafe {
                if let Some(audio) = &self.audio {
                    audio.markAsFinished();
                }
                if let Some(screen) = &self.screen {
                    screen.markAsFinished();
                }
                #[cfg(test)]
                if let Some((video, _)) = &self.video {
                    video.markAsFinished();
                }
                if let Some(end) = end {
                    self.writer.endSessionAtSourceTime(end);
                }
            }
            let completion = Arc::new((Mutex::new(false), Condvar::new()));
            let signal = Arc::clone(&completion);
            let callback = RcBlock::new(move || {
                let (lock, wake) = &*signal;
                *lock.lock().unwrap_or_else(PoisonError::into_inner) = true;
                wake.notify_all();
            });
            // SAFETY: The callback owns only Send + Sync synchronization state.
            unsafe { self.writer.finishWritingWithCompletionHandler(&callback) };
            let (lock, wake) = &*completion;
            let (done, _) = wake
                .wait_timeout_while(
                    lock.lock().unwrap_or_else(PoisonError::into_inner),
                    timeout,
                    |done| !*done,
                )
                .unwrap_or_else(PoisonError::into_inner);
            let done = *done;
            // SAFETY: Status is a thread-safe property.
            match unsafe { self.writer.status() } {
                AVAssetWriterStatus::Completed => Ok(()),
                _ if !done => {
                    // SAFETY: The writer is still finishing; cancelling stops it.
                    unsafe { self.writer.cancelWriting() };
                    Err("timed out finishing the file".into())
                }
                _ => Err(self.message("finish writing")),
            }
        })
    }

    pub(crate) fn cancel(&self) {
        objc2::rc::autoreleasepool(|_| {
            if self.is_writing() {
                // SAFETY: Calls are serialized by the owner.
                unsafe { self.writer.cancelWriting() };
            }
        })
    }

    fn message(&self, operation: &str) -> String {
        // SAFETY: Error and status are thread-safe properties.
        unsafe {
            self.writer.error().map_or_else(
                || format!("{operation}: writer status {:?}", self.writer.status()),
                |error| format!("{operation}: {}", error.localizedDescription()),
            )
        }
    }
}

fn create(path: &Path, file_type: &AVFileType) -> Result<Retained<AVAssetWriter>, String> {
    let path = path
        .to_str()
        .ok_or_else(|| format!("{} is not valid UTF-8", path.display()))?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    // SAFETY: The URL and file type are valid; the writer retains them.
    let writer = unsafe { AVAssetWriter::assetWriterWithURL_fileType_error(&url, file_type) }
        .map_err(|error| error.localizedDescription().to_string())?;
    // A 48 kHz movie timescale represents every audio frame and every millisecond exactly. The
    // header goes before the samples, so a browser or a chat app plays the file as it arrives
    // rather than after its last byte; finishing moves it there.
    // SAFETY: Configuration is mutable before writing starts.
    unsafe {
        writer.setMovieTimeScale(AUDIO_SAMPLE_RATE.cast_signed());
        writer.setShouldOptimizeForNetworkUse(true);
    }
    Ok(writer)
}

fn add_aac_input(
    writer: &AVAssetWriter,
    realtime: bool,
) -> Result<Retained<AVAssetWriterInput>, String> {
    // SAFETY: Framework constants are immutable process-lifetime objects.
    let (media_type, format_key, rate_key, channels_key, bit_rate_key) = unsafe {
        (
            AVMediaTypeAudio.ok_or("AVMediaTypeAudio is unavailable")?,
            AVFormatIDKey.ok_or("AVFormatIDKey is unavailable")?,
            AVSampleRateKey.ok_or("AVSampleRateKey is unavailable")?,
            AVNumberOfChannelsKey.ok_or("AVNumberOfChannelsKey is unavailable")?,
            AVEncoderBitRateKey.ok_or("AVEncoderBitRateKey is unavailable")?,
        )
    };
    let format = NSNumber::new_u32(kAudioFormatMPEG4AAC);
    let rate = NSNumber::new_f64(f64::from(AUDIO_SAMPLE_RATE));
    let channels = NSNumber::new_u32(AUDIO_CHANNELS);
    let bit_rate = NSNumber::new_u32(AAC_BIT_RATE);
    let settings = NSDictionary::from_slices(
        &[format_key, rate_key, channels_key, bit_rate_key],
        &[
            &*format as &AnyObject,
            &*rate as &AnyObject,
            &*channels as &AnyObject,
            &*bit_rate as &AnyObject,
        ],
    );
    // SAFETY: The settings fully specify AAC-LC at 48 kHz stereo.
    let input = unsafe {
        AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
            media_type,
            Some(&settings),
        )
    };
    // SAFETY: The input is unattached and writing has not started.
    if !unsafe { writer.canAddInput(&input) } {
        return Err("the writer cannot take an AAC input".into());
    }
    // SAFETY: `canAddInput` succeeded and writing has not started.
    unsafe {
        input.setExpectsMediaDataInRealTime(realtime);
        writer.addInput(&input);
    }
    Ok(input)
}

/// Hardware H.264 or HEVC for screen frames. The quality is the knee measured on Retina text:
/// 0.6 loses 4 dB of luma PSNR, 0.8 gains 2 dB for twice the bytes. A live input turns
/// VideoToolbox's real-time mode on, which spends more bytes for less detail on screen content
/// (38.8 dB at 98 MB/min against 43.4 dB at 56 MB/min), so it is turned back off. Without
/// reordering, the final-frame hold never needs a skipped picture. Both codecs carry the same
/// Rec. 709 tags, so a P3 or XDR display's colors read the same from either.
fn add_screen_input(
    writer: &AVAssetWriter,
    codec: ScreenCodec,
    (width, height): (u32, u32),
    fps: u32,
    quality: f64,
    encoding: Encoding,
) -> Result<Retained<AVAssetWriterInput>, String> {
    // VideoToolbox's name by value: AVFoundation has no constant for it.
    let hevc_main = NSString::from_str("HEVC_Main_AutoLevel");
    // SAFETY: Framework constants are immutable process-lifetime objects.
    let (codec_type, profile): (_, &NSString) = unsafe {
        match codec {
            ScreenCodec::Hevc => (
                AVVideoCodecTypeHEVC.ok_or("AVVideoCodecTypeHEVC is unavailable")?,
                &hevc_main,
            ),
            ScreenCodec::H264 => (
                AVVideoCodecTypeH264.ok_or("AVVideoCodecTypeH264 is unavailable")?,
                AVVideoProfileLevelH264HighAutoLevel
                    .ok_or("the H.264 High profile is unavailable")?,
            ),
        }
    };
    // SAFETY: As above.
    let (media_type, codec_key, width_key, height_key) = unsafe {
        (
            AVMediaTypeVideo.ok_or("AVMediaTypeVideo is unavailable")?,
            AVVideoCodecKey.ok_or("AVVideoCodecKey is unavailable")?,
            AVVideoWidthKey.ok_or("AVVideoWidthKey is unavailable")?,
            AVVideoHeightKey.ok_or("AVVideoHeightKey is unavailable")?,
        )
    };
    // SAFETY: As above.
    let (color_key, compression_key, specification_key) = unsafe {
        (
            AVVideoColorPropertiesKey.ok_or("AVVideoColorPropertiesKey is unavailable")?,
            AVVideoCompressionPropertiesKey
                .ok_or("AVVideoCompressionPropertiesKey is unavailable")?,
            AVVideoEncoderSpecificationKey
                .ok_or("AVVideoEncoderSpecificationKey is unavailable")?,
        )
    };
    // SAFETY: As above.
    let color = unsafe {
        NSDictionary::from_slices(
            &[
                AVVideoColorPrimariesKey.ok_or("AVVideoColorPrimariesKey is unavailable")?,
                AVVideoTransferFunctionKey.ok_or("AVVideoTransferFunctionKey is unavailable")?,
                AVVideoYCbCrMatrixKey.ok_or("AVVideoYCbCrMatrixKey is unavailable")?,
            ],
            &[
                AVVideoColorPrimaries_ITU_R_709_2.ok_or("Rec. 709 primaries are unavailable")?
                    as &AnyObject,
                AVVideoTransferFunction_ITU_R_709_2.ok_or("Rec. 709 transfer is unavailable")?
                    as &AnyObject,
                AVVideoYCbCrMatrix_ITU_R_709_2.ok_or("the Rec. 709 matrix is unavailable")?
                    as &AnyObject,
            ],
        )
    };
    // VideoToolbox's keys by value: `objc2-video-toolbox` is not a dependency.
    let realtime_key = NSString::from_str("RealTime");
    let limits_key = NSString::from_str("DataRateLimits");
    let quality = NSNumber::new_f64(quality.clamp(0.0, 1.0));
    let rate = NSNumber::new_u32(fps);
    let keyframe = NSNumber::new_f64(KEYFRAME_SECONDS);
    let off = NSNumber::new_bool(false);
    // The ceiling as VideoToolbox takes it: bytes, and the seconds they are counted over.
    let limits = encoding.peak_bits.map(|bits| {
        NSArray::from_retained_slice(&[NSNumber::new_u32(bits / 8), NSNumber::new_f64(1.0)])
    });
    // SAFETY: As above.
    let mut keys = unsafe {
        vec![
            AVVideoQualityKey.ok_or("AVVideoQualityKey is unavailable")?,
            AVVideoExpectedSourceFrameRateKey
                .ok_or("AVVideoExpectedSourceFrameRateKey is unavailable")?,
            AVVideoMaxKeyFrameIntervalDurationKey
                .ok_or("AVVideoMaxKeyFrameIntervalDurationKey is unavailable")?,
            AVVideoAllowFrameReorderingKey
                .ok_or("AVVideoAllowFrameReorderingKey is unavailable")?,
            AVVideoProfileLevelKey.ok_or("AVVideoProfileLevelKey is unavailable")?,
            &*realtime_key,
        ]
    };
    let mut values = vec![
        &*quality as &AnyObject,
        &*rate as &AnyObject,
        &*keyframe as &AnyObject,
        &*off as &AnyObject,
        profile as &AnyObject,
        &*off as &AnyObject,
    ];
    if let Some(limits) = &limits {
        keys.push(&*limits_key);
        values.push(&**limits as &AnyObject);
    }
    let compression = NSDictionary::from_slices(&keys, &values);
    // Prefer VideoToolbox's hardware encoder, while allowing software fallback if hardware
    // encoder sessions are unavailable (e.g., virtualized or resource-constrained environments).
    let hardware = NSDictionary::from_slices(
        &[&*NSString::from_str(if encoding.hardware_only {
            "RequireHardwareAcceleratedVideoEncoder"
        } else {
            "EnableHardwareAcceleratedVideoEncoder"
        })],
        &[&*NSNumber::new_bool(true) as &AnyObject],
    );
    let width = NSNumber::new_u32(width);
    let height = NSNumber::new_u32(height);
    let settings = NSDictionary::from_slices(
        &[
            codec_key,
            width_key,
            height_key,
            color_key,
            compression_key,
            specification_key,
        ],
        &[
            codec_type as &AnyObject,
            &*width as &AnyObject,
            &*height as &AnyObject,
            &*color as &AnyObject,
            &*compression as &AnyObject,
            &*hardware as &AnyObject,
        ],
    );
    // An input made from settings the writer cannot apply raises instead of failing, so a frame
    // no encoder takes (H.264 past 4096 pixels a side) is refused here.
    // SAFETY: The settings are a complete dictionary and writing has not started.
    if !unsafe { writer.canApplyOutputSettings_forMediaType(Some(&settings), media_type) } {
        return Err(format!(
            "no {codec:?} encoder takes {width:?}×{height:?} screen frames"
        ));
    }
    // SAFETY: The settings fully specify the video output, and the writer can apply them.
    let input = unsafe {
        AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
            media_type,
            Some(&settings),
        )
    };
    // SAFETY: The input is unattached and writing has not started.
    if !unsafe { writer.canAddInput(&input) } {
        return Err(format!("the writer cannot take a {codec:?} input"));
    }
    // SAFETY: `canAddInput` succeeded and writing has not started.
    unsafe {
        input.setExpectsMediaDataInRealTime(true);
        input.setMediaTimeScale(VIDEO_TIMESCALE);
        writer.addInput(&input);
    }
    Ok(input)
}

#[cfg(test)]
pub(crate) mod fixtures {
    //! Media fixtures written in-test, so no test needs screen capture or a microphone.

    use std::ffi::c_void;
    use std::ptr::NonNull;

    use objc2_av_foundation::{
        AVAssetWriterInputPixelBufferAdaptor, AVVideoCodecTypeH264,
        AVVideoProfileLevelH264HighAutoLevel,
    };
    use objc2_core_audio_types::{
        AudioStreamBasicDescription, kAudioFormatFlagIsFloat, kAudioFormatFlagIsPacked,
        kAudioFormatFlagsNativeEndian, kAudioFormatLinearPCM,
    };
    use objc2_core_foundation::CFRetained;
    use objc2_core_media::{
        CMAudioFormatDescriptionCreate, CMBlockBuffer, CMFormatDescription, CMItemCount,
        CMSampleTimingInfo, kCMTimeInvalid,
    };
    use objc2_core_video::{
        CVPixelBuffer, CVPixelBufferCreate, CVPixelBufferGetBaseAddress,
        CVPixelBufferGetBytesPerRow, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
        CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_32BGRA,
    };

    use super::*;
    use crate::time::MediaTime;

    const BYTES_PER_FRAME: u32 = 8;

    pub(crate) fn cm_time(time: MediaTime) -> CMTime {
        // SAFETY: MediaTime guarantees a non-negative value and a positive timescale.
        unsafe { CMTime::new(time.value(), time.timescale()) }
    }

    impl AvWriter {
        /// An H.264 MP4 writer at `width`×`height`, with an AAC input when `with_audio`.
        pub(crate) fn mp4(path: &Path, width: usize, height: usize, with_audio: bool) -> Self {
            Self::mp4_with(path, width, height, with_audio, false)
        }

        /// Like [`Self::mp4`], but High profile with frame reordering (B-frames) allowed.
        pub(crate) fn mp4_reordered(
            path: &Path,
            width: usize,
            height: usize,
            with_audio: bool,
        ) -> Self {
            Self::mp4_with(path, width, height, with_audio, true)
        }

        fn mp4_with(
            path: &Path,
            width: usize,
            height: usize,
            with_audio: bool,
            reordered: bool,
        ) -> Self {
            // SAFETY: Framework constants are immutable process-lifetime objects.
            let file_type = unsafe { AVFileTypeMPEG4 }.expect("AVFileTypeMPEG4");
            let writer = create(path, file_type).expect("create writer");
            // SAFETY: Framework constants are immutable process-lifetime objects.
            let (media_type, codec_key, width_key, height_key, codec) = unsafe {
                (
                    AVMediaTypeVideo.expect("video"),
                    AVVideoCodecKey.expect("codec key"),
                    AVVideoWidthKey.expect("width key"),
                    AVVideoHeightKey.expect("height key"),
                    AVVideoCodecTypeH264.expect("h264"),
                )
            };
            let width_number = NSNumber::new_usize(width);
            let height_number = NSNumber::new_usize(height);
            let mut keys = vec![codec_key, width_key, height_key];
            let mut values = vec![
                codec as &AnyObject,
                &*width_number as &AnyObject,
                &*height_number as &AnyObject,
            ];
            // SAFETY: Framework constants are immutable process-lifetime objects.
            let (compression_key, reorder_key, profile_key, high_profile) = unsafe {
                (
                    AVVideoCompressionPropertiesKey.expect("compression key"),
                    AVVideoAllowFrameReorderingKey.expect("reordering key"),
                    AVVideoProfileLevelKey.expect("profile key"),
                    AVVideoProfileLevelH264HighAutoLevel.expect("high profile"),
                )
            };
            let allow = NSNumber::new_bool(true);
            let compression = NSDictionary::from_slices(
                &[reorder_key, profile_key],
                &[&*allow as &AnyObject, high_profile as &AnyObject],
            );
            if reordered {
                keys.push(compression_key);
                values.push(&*compression as &AnyObject);
            }
            let settings = NSDictionary::from_slices(&keys, &values);
            // SAFETY: The settings fully specify H.264 output.
            let input = unsafe {
                AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
                    media_type,
                    Some(&settings),
                )
            };
            // SAFETY: Writing has not started.
            unsafe {
                assert!(writer.canAddInput(&input));
                input.setExpectsMediaDataInRealTime(false);
                input.setMediaTimeScale(30_000);
                writer.addInput(&input);
            }
            let audio = with_audio.then(|| add_aac_input(&writer, false).expect("audio input"));
            let pixel_format = NSNumber::new_u32(kCVPixelFormatType_32BGRA);
            let attributes = NSDictionary::from_slices(
                &[
                    &*NSString::from_str("PixelFormatType"),
                    &*NSString::from_str("Width"),
                    &*NSString::from_str("Height"),
                ],
                &[
                    &*pixel_format as &AnyObject,
                    &*width_number as &AnyObject,
                    &*height_number as &AnyObject,
                ],
            );
            // SAFETY: The attributes match every buffer the fixtures append.
            let adaptor = unsafe {
                AVAssetWriterInputPixelBufferAdaptor::assetWriterInputPixelBufferAdaptorWithAssetWriterInput_sourcePixelBufferAttributes(
                    &input,
                    Some(&attributes),
                )
            };
            let writer = Self {
                writer,
                audio,
                screen: None,
                video: Some((input, adaptor)),
            };
            writer.start(cm_time(MediaTime::ZERO)).expect("start");
            writer
        }

        pub(crate) fn append_frame(&self, buffer: &CVPixelBuffer, at: MediaTime) {
            let (input, adaptor) = self.video.as_ref().expect("video input");
            // SAFETY: Calls are serialized on the test thread.
            unsafe {
                while !input.isReadyForMoreMediaData() {
                    std::thread::sleep(Duration::from_millis(2));
                }
                assert!(adaptor.appendPixelBuffer_withPresentationTime(buffer, cm_time(at)));
            }
        }

        /// Appends interleaved stereo float PCM starting at `start_frame`, blocking until the
        /// input takes it.
        pub(crate) fn append_pcm(&self, samples: &[f32], start_frame: u64) {
            let buffer = pcm_sample_buffer(samples, start_frame, AUDIO_SAMPLE_RATE);
            let input = self.audio.as_ref().expect("audio input");
            // SAFETY: Calls are serialized on the test thread.
            unsafe {
                while !input.isReadyForMoreMediaData() {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            assert_eq!(self.append_audio(&buffer), Ok(true));
        }
    }

    /// The kinds of a file's top-level boxes, in order: `moov` before `mdat` in a file that
    /// plays as it arrives.
    pub(crate) fn top_level_boxes(path: &Path) -> Vec<String> {
        let bytes = std::fs::read(path).expect("read the file");
        let mut kinds = Vec::new();
        let mut offset = 0;
        while offset + 8 <= bytes.len() {
            let size = u32::from_be_bytes(bytes[offset..offset + 4].try_into().expect("size"));
            kinds.push(String::from_utf8_lossy(&bytes[offset + 4..offset + 8]).into_owned());
            offset += match size {
                0 => break,
                1 => usize::try_from(u64::from_be_bytes(
                    bytes[offset + 8..offset + 16]
                        .try_into()
                        .expect("large size"),
                ))
                .expect("box size"),
                size => size as usize,
            };
        }
        kinds
    }

    /// A solid BGRA pixel buffer.
    pub(crate) fn solid_bgra(
        width: usize,
        height: usize,
        color: [u8; 4],
    ) -> CFRetained<CVPixelBuffer> {
        bgra(width, height, |_, _| color)
    }

    /// A BGRA pixel buffer with each pixel's color from `pixel(x, y)`.
    pub(crate) fn bgra(
        width: usize,
        height: usize,
        pixel: impl Fn(usize, usize) -> [u8; 4],
    ) -> CFRetained<CVPixelBuffer> {
        let mut buffer = std::ptr::null_mut();
        // SAFETY: Valid dimensions and format; CoreVideo writes a +1 buffer to `buffer`.
        let status = unsafe {
            CVPixelBufferCreate(
                None,
                width,
                height,
                kCVPixelFormatType_32BGRA,
                None,
                NonNull::from(&mut buffer),
            )
        };
        assert_eq!(status, 0);
        // SAFETY: A successful create returned a non-null +1 buffer.
        let buffer = unsafe { CFRetained::from_raw(NonNull::new(buffer).expect("pixel buffer")) };
        // SAFETY: The buffer is locked while its bytes are written.
        unsafe {
            assert_eq!(
                CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags(0)),
                0
            );
            let base = CVPixelBufferGetBaseAddress(&buffer).cast::<u8>();
            let bytes_per_row = CVPixelBufferGetBytesPerRow(&buffer);
            for y in 0..height {
                for x in 0..width {
                    let color = pixel(x, y);
                    base.add(y * bytes_per_row + x * 4)
                        .copy_from_nonoverlapping(color.as_ptr(), color.len());
                }
            }
            assert_eq!(
                CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0)),
                0
            );
        }
        buffer
    }

    fn pcm_format() -> CFRetained<CMFormatDescription> {
        let mut description = std::ptr::null();
        let asbd = AudioStreamBasicDescription {
            mSampleRate: f64::from(AUDIO_SAMPLE_RATE),
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat
                | kAudioFormatFlagIsPacked
                | kAudioFormatFlagsNativeEndian,
            mBytesPerPacket: BYTES_PER_FRAME,
            mFramesPerPacket: 1,
            mBytesPerFrame: BYTES_PER_FRAME,
            mChannelsPerFrame: AUDIO_CHANNELS,
            mBitsPerChannel: 32,
            mReserved: 0,
        };
        // SAFETY: The description fully describes packed float stereo PCM.
        let status = unsafe {
            CMAudioFormatDescriptionCreate(
                None,
                NonNull::from(&asbd),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                None,
                NonNull::from(&mut description),
            )
        };
        assert_eq!(status, 0);
        // SAFETY: A successful create returned a non-null +1 description.
        unsafe { CFRetained::from_raw(NonNull::new(description.cast_mut()).expect("format")) }
    }

    /// Interleaved stereo float PCM as a sample buffer at `start_frame / timescale`.
    pub(crate) fn pcm_sample_buffer(
        samples: &[f32],
        start_frame: u64,
        timescale: u32,
    ) -> CFRetained<CMSampleBuffer> {
        let format = pcm_format();
        let byte_len = std::mem::size_of_val(samples);
        let mut block = std::ptr::null_mut();
        // SAFETY: A null memory block asks CoreMedia to allocate `byte_len` bytes.
        let status = unsafe {
            CMBlockBuffer::create_with_memory_block(
                None,
                std::ptr::null_mut(),
                byte_len,
                None,
                std::ptr::null(),
                0,
                byte_len,
                0,
                NonNull::from(&mut block),
            )
        };
        assert_eq!(status, 0);
        // SAFETY: A successful create returned a non-null +1 block.
        let block = unsafe { CFRetained::from_raw(NonNull::new(block).expect("block")) };
        let source = NonNull::new(samples.as_ptr().cast_mut().cast::<c_void>()).expect("samples");
        // SAFETY: `source` covers `byte_len` initialized bytes; CoreMedia copies them.
        assert_eq!(
            unsafe { CMBlockBuffer::replace_data_bytes(source, &block, 0, byte_len) },
            0
        );
        let timing = CMSampleTimingInfo {
            // SAFETY: Exact positive times.
            duration: unsafe { CMTime::new(1, AUDIO_SAMPLE_RATE.cast_signed()) },
            presentationTimeStamp: unsafe {
                CMTime::new(
                    i64::try_from(start_frame).expect("start"),
                    timescale.cast_signed(),
                )
            },
            // SAFETY: An immutable CoreMedia constant, copied by value.
            decodeTimeStamp: unsafe { kCMTimeInvalid },
        };
        let frames = samples.len() / AUDIO_CHANNELS as usize;
        let sample_size = BYTES_PER_FRAME as usize;
        let mut sample_buffer = std::ptr::null_mut();
        // SAFETY: The block holds `frames` packed PCM frames matching `format`.
        let status = unsafe {
            CMSampleBuffer::create_ready(
                None,
                Some(&block),
                Some(&format),
                CMItemCount::try_from(frames).expect("frames"),
                1,
                &raw const timing,
                1,
                &raw const sample_size,
                NonNull::from(&mut sample_buffer),
            )
        };
        assert_eq!(status, 0);
        // SAFETY: A successful create returned a non-null +1 sample buffer.
        unsafe { CFRetained::from_raw(NonNull::new(sample_buffer).expect("sample buffer")) }
    }

    /// Stereo 440 Hz tone frames `start..start + frames`.
    pub(crate) fn tone(start: u64, frames: u64) -> Vec<f32> {
        (start..start + frames)
            .flat_map(|frame| {
                #[allow(clippy::cast_precision_loss)]
                let phase = frame as f32 * 440.0 / 48_000.0 * std::f32::consts::TAU;
                let sample = phase.sin() * 0.25;
                [sample, sample]
            })
            .collect()
    }
}
