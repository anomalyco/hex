//! [`Encoder::H264`](crate::Encoder::H264)'s and [`Encoder::Hevc`](crate::Encoder::Hevc)'s
//! movie: the stream's frames appended to an `AVAssetWriter` as hardware video at a quality sized
//! for text. `SCRecordingOutput` takes only a codec and picks its own rate, which starves text in
//! a busy picture.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use objc2_core_foundation::CFType;
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_core_video::{CVAttachmentMode, kCVImageBufferCGColorSpaceKey};
use screencapturekit::cm::{CMSampleBuffer, CMTime, SCFrameStatus};

use crate::av_writer::{AvWriter, ScreenCodec};
use crate::session::RecordingEvent;
use crate::system_audio::in_timescale;
use crate::time::{HostTime, MediaTime};

const FINISH_TIMEOUT: Duration = Duration::from_secs(20);

/// The color space the stream is asked for. Each frame is tagged with it, so the writer matches
/// it to the movie's Rec. 709 tags the way Apple's players undo.
pub(crate) const STREAM_COLOR_SPACE: &str = "kCGColorSpaceSRGB";

struct State {
    writer: Option<AvWriter>,
    /// Whether `AVAssetWriter::startWriting` has succeeded.
    started: bool,
    /// The session start time passed to `startSessionAtSourceTime:`, called at most once.
    session_start: Option<CMTime>,
    /// Frames composited before this are left out.
    attached: Option<HostTime>,
    /// The first written frame's presentation time: the movie's time zero.
    first: Option<CMTime>,
    /// Where the movie ends, once detached.
    end: Option<CMTime>,
    /// Frames the encoder was not ready for.
    dropped: u64,
    failed: bool,
}

pub(crate) struct VideoWriter {
    path: PathBuf,
    events: Sender<RecordingEvent>,
    state: Mutex<State>,
    finish_thread: Mutex<Option<JoinHandle<()>>>,
}

impl VideoWriter {
    /// A `codec` movie at `path` for `size` pixel frames arriving at up to `fps`. Results
    /// arrive on `events` as they would from a recording output.
    pub(crate) fn create(
        path: &Path,
        codec: ScreenCodec,
        size: (u32, u32),
        fps: u32,
        quality: f64,
        events: Sender<RecordingEvent>,
    ) -> Result<Arc<Self>, String> {
        let writer = AvWriter::screen(path, codec, size, fps, quality)?;
        Ok(Arc::new(Self {
            path: path.to_path_buf(),
            events,
            state: Mutex::new(State {
                writer: Some(writer),
                started: false,
                session_start: None,
                attached: None,
                first: None,
                end: None,
                dropped: 0,
                failed: false,
            }),
            finish_thread: Mutex::new(None),
        }))
    }

    /// Writes frames composited from `at` on.
    pub(crate) fn attach(&self, at: HostTime) {
        self.lock().attached = Some(at);
    }

    /// Appends one stream frame. Called on the stream's queue; never blocks on the encoder: a
    /// frame it is not ready for is dropped, and the previous one lasts until the next.
    pub(crate) fn append(
        &self,
        sample: &CMSampleBuffer,
        status: Option<SCFrameStatus>,
        display_time: Option<u64>,
    ) {
        let mut guard = self.lock();
        let state = &mut *guard;
        if state.failed || state.end.is_some() {
            return;
        }
        let (Some(attached), Some(display_time)) = (state.attached, display_time) else {
            return;
        };
        // Idle, blank and suspended frames carry no new picture.
        if display_time < attached.ticks()
            || !matches!(
                status,
                Some(SCFrameStatus::Complete | SCFrameStatus::Started)
            )
        {
            return;
        }
        let pts = sample.presentation_timestamp();
        if !pts.is_valid() || pts.timescale <= 0 {
            return;
        }
        // SAFETY: `apple_cf`'s `CMSampleBuffer` wraps a live, retained `CMSampleBufferRef`, the
        // same object `objc2-core-media` describes.
        let native = unsafe { &*sample.as_ptr().cast::<objc2_core_media::CMSampleBuffer>() };
        // SAFETY: A live sample buffer; a screen frame's image buffer is a pixel buffer.
        let Some(image) = (unsafe { native.image_buffer() }) else {
            return;
        };
        tag_srgb(&image);
        let Some(writer) = state.writer.as_ref() else {
            return;
        };
        if !state.started {
            if let Err(error) = writer.start_writing() {
                state.failed = true;
                let _ = self.events.send(RecordingEvent::Failed(error));
                return;
            }
            state.started = true;
        }
        if state.first.is_none() {
            if !writer.is_video_ready() {
                state.dropped += 1;
                return;
            }
            if state.session_start.is_none() {
                // SAFETY: A valid, positive-timescale time; `start_session` is called once.
                let start = unsafe { objc2_core_media::CMTime::new(pts.value, pts.timescale) };
                writer.start_session(start);
                state.session_start = Some(pts);
            }
            match writer.append_video(native) {
                Ok(true) => {
                    state.first = Some(state.session_start.unwrap_or(pts));
                    let _ = self.events.send(RecordingEvent::Started);
                }
                Ok(false) => state.dropped += 1,
                Err(error) => {
                    state.failed = true;
                    let _ = self.events.send(RecordingEvent::Failed(error));
                }
            }
            return;
        }
        match writer.append_video(native) {
            Ok(true) => {}
            Ok(false) => state.dropped += 1,
            Err(error) => {
                state.failed = true;
                let _ = self.events.send(RecordingEvent::Failed(error));
            }
        }
    }

    /// Ends the movie at `at` and finishes it on a thread of its own; the result arrives as
    /// [`RecordingEvent::Finished`] or [`RecordingEvent::Failed`].
    pub(crate) fn detach(&self, at: HostTime) -> Result<(), String> {
        let (writer, first, end, dropped) = {
            let mut state = self.lock();
            let writer = state
                .writer
                .take()
                .ok_or("the movie was already detached")?;
            let end = state
                .first
                .and_then(|first| in_timescale(at, first.timescale))
                .filter(|end| state.first.is_some_and(|first| end.value > first.value));
            state.end = end.or(state.first);
            (writer, state.first, end, state.dropped)
        };
        let events = self.events.clone();
        let path = self.path.clone();
        let slot = Arc::new(Mutex::new(Some(writer)));
        let cleanup = Arc::clone(&slot);
        let spawned = thread::Builder::new()
            .name("capture-video-finish".into())
            .spawn(move || {
                let Some(writer) = slot.lock().unwrap_or_else(PoisonError::into_inner).take()
                else {
                    return;
                };
                if first.is_none() {
                    writer.cancel();
                    let _ = std::fs::remove_file(&path);
                    let _ = events.send(RecordingEvent::Failed("no frames were recorded".into()));
                    return;
                }
                if dropped > 0 {
                    tracing::info!(dropped, "the encoder skipped frames it was not ready for");
                }
                // SAFETY: Each time is valid with a positive timescale.
                let end = end
                    .map(|end| unsafe { objc2_core_media::CMTime::new(end.value, end.timescale) });
                let _ = events.send(match writer.finish(end, FINISH_TIMEOUT) {
                    Ok(()) => RecordingEvent::Finished,
                    Err(error) => RecordingEvent::Failed(error),
                });
            });
        let handle = match spawned {
            Ok(handle) => handle,
            Err(error) => {
                if let Some(writer) = cleanup
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                {
                    writer.cancel();
                }
                let _ = std::fs::remove_file(&self.path);
                let message = error.to_string();
                let _ = self.events.send(RecordingEvent::Failed(message.clone()));
                return Err(message);
            }
        };
        *self
            .finish_thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(handle);
        Ok(())
    }

    /// Ensures the writer is no longer open and joins `capture-video-finish` within `deadline`
    /// (`AvWriter::finish` already enforces [`FINISH_TIMEOUT`] internally).
    pub(crate) fn join_finish(&self, deadline: Instant) {
        self.cancel();
        let handle = self
            .finish_thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(handle) = handle else {
            return;
        };
        let cap = (Instant::now() + FINISH_TIMEOUT + Duration::from_secs(1)).max(deadline);
        while !handle.is_finished() && Instant::now() < cap {
            thread::sleep(Duration::from_millis(5));
        }
        if handle.is_finished() {
            let _ = handle.join();
        } else {
            tracing::warn!("capture-video-finish did not exit within deadline");
        }
    }

    /// From the first frame to the end, once detached.
    pub(crate) fn recorded_duration(&self) -> Option<MediaTime> {
        let state = self.lock();
        let (first, end) = (state.first?, state.end?);
        MediaTime::new(end.value.checked_sub(first.value)?, first.timescale)
    }

    /// Abandons the movie, for a source that failed to start or skipped detach.
    pub(crate) fn cancel(&self) {
        if let Some(writer) = self.lock().writer.take() {
            writer.cancel();
            let _ = std::fs::remove_file(&self.path);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Tags a frame as sRGB when the stream left it untagged, so the writer converts what the
/// stream was asked for rather than guessing.
fn tag_srgb(image: &objc2_core_video::CVImageBuffer) {
    // SAFETY: Reading and setting an attachment on a live buffer; the value is a color space.
    unsafe {
        if image.has_attachment(kCVImageBufferCGColorSpaceKey) {
            return;
        }
        if let Some(space) = CGColorSpace::with_name(Some(kCGColorSpaceSRGB)) {
            image.set_attachment(
                kCVImageBufferCGColorSpaceKey,
                <CGColorSpace as AsRef<CFType>>::as_ref(&space),
                CVAttachmentMode::ShouldPropagate,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ptr::NonNull;

    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_av_foundation::{AVMediaTypeVideo, AVURLAsset};
    use objc2_core_foundation::{CFRetained, CFString};
    use objc2_core_media::{
        CMSampleTimingInfo, CMVideoFormatDescriptionCreateForImageBuffer,
        kCMFormatDescriptionExtension_ColorPrimaries,
        kCMFormatDescriptionExtension_TransferFunction, kCMFormatDescriptionExtension_YCbCrMatrix,
        kCMTimeInvalid,
    };
    use objc2_foundation::{NSString, NSURL};

    use super::*;
    use crate::av_writer::fixtures::{bgra, top_level_boxes};
    use crate::av_writer::{Encoding, peak_bit_rate};
    use crate::probe::probe;

    /// A screen frame as `ScreenCaptureKit` would hand it over, untagged.
    fn frame(index: usize) -> CFRetained<objc2_core_media::CMSampleBuffer> {
        let buffer = bgra(640, 360, |x, y| {
            let on = (x / 8 + y / 8 + index) % 2 == 0;
            if on {
                [20, 30, 200, 255]
            } else {
                [235, 235, 240, 255]
            }
        });
        sample(&buffer, index)
    }

    /// `buffer` as the stream's frame `index` at 60 fps.
    fn sample(
        buffer: &objc2_core_video::CVPixelBuffer,
        index: usize,
    ) -> CFRetained<objc2_core_media::CMSampleBuffer> {
        tag_srgb(buffer);
        let mut format = std::ptr::null();
        // SAFETY: A live pixel buffer; CoreMedia writes a +1 description.
        let status = unsafe {
            CMVideoFormatDescriptionCreateForImageBuffer(None, buffer, NonNull::from(&mut format))
        };
        assert_eq!(status, 0);
        // SAFETY: A successful create returned a non-null +1 description.
        let format = unsafe { CFRetained::from_raw(NonNull::new(format.cast_mut()).unwrap()) };
        let timing = CMSampleTimingInfo {
            // SAFETY: Exact positive times.
            duration: unsafe { objc2_core_media::CMTime::new(1_000, 60_000) },
            presentationTimeStamp: unsafe {
                objc2_core_media::CMTime::new(i64::try_from(index * 1_000).unwrap(), 60_000)
            },
            // SAFETY: An immutable CoreMedia constant, copied by value.
            decodeTimeStamp: unsafe { kCMTimeInvalid },
        };
        let mut sample = std::ptr::null_mut();
        // SAFETY: The buffer matches its description; CoreMedia writes a +1 sample buffer.
        let status = unsafe {
            objc2_core_media::CMSampleBuffer::create_ready_with_image_buffer(
                None,
                buffer,
                &format,
                NonNull::from(&timing),
                NonNull::from(&mut sample),
            )
        };
        assert_eq!(status, 0);
        // SAFETY: A successful create returned a non-null +1 sample buffer.
        unsafe { CFRetained::from_raw(NonNull::new(sample).unwrap()) }
    }

    /// Writes `frames` to `writer` at 60 fps and returns the movie's bytes.
    fn write(
        writer: AvWriter,
        path: &Path,
        frames: &[CFRetained<objc2_core_media::CMSampleBuffer>],
    ) -> u64 {
        // SAFETY: Exact times.
        writer
            .start(unsafe { objc2_core_media::CMTime::new(0, 60_000) })
            .unwrap();
        for frame in frames {
            while !writer.append_video(frame).unwrap() {
                thread::sleep(Duration::from_millis(2));
            }
        }
        // SAFETY: Exact times.
        let end = unsafe {
            objc2_core_media::CMTime::new(i64::try_from(frames.len() * 1_000).unwrap(), 60_000)
        };
        writer.finish(Some(end), FINISH_TIMEOUT).unwrap();
        std::fs::metadata(path).unwrap().len()
    }

    /// The movie's codec and its color tags: primaries, transfer function and matrix.
    fn tags(path: &Path) -> (String, [String; 3]) {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str().unwrap()));
        // SAFETY: A local file asset, read synchronously; the format description outlives the
        // track array it came from.
        unsafe {
            let asset = AVURLAsset::URLAssetWithURL_options(&url, None);
            #[allow(deprecated)]
            let tracks = asset.tracksWithMediaType(AVMediaTypeVideo.unwrap());
            let track = tracks.firstObject().unwrap();
            let formats: Retained<objc2_foundation::NSArray> = track.formatDescriptions();
            let format: Retained<AnyObject> = formats.firstObject().unwrap();
            let format =
                &*(Retained::as_ptr(&format).cast::<objc2_core_media::CMFormatDescription>());
            let tag = |key: &CFString| {
                let value = format.extension(key).unwrap();
                (*(CFRetained::as_ptr(&value).as_ptr().cast::<CFString>())).to_string()
            };
            (
                String::from_utf8_lossy(&format.media_sub_type().to_be_bytes()).into_owned(),
                [
                    tag(kCMFormatDescriptionExtension_ColorPrimaries),
                    tag(kCMFormatDescriptionExtension_TransferFunction),
                    tag(kCMFormatDescriptionExtension_YCbCrMatrix),
                ],
            )
        }
    }

    #[test]
    fn writes_tagged_h264_and_hevc_movies_that_play_as_they_arrive() {
        let dir = crate::test_dir::tempdir().unwrap();
        let frames: Vec<_> = (0..30).map(frame).collect();
        for (codec, sub_type) in [(ScreenCodec::H264, "avc1"), (ScreenCodec::Hevc, "hvc1")] {
            let path = dir.path().join(format!("{sub_type}.mp4"));
            let writer =
                AvWriter::screen(&path, codec, (640, 360), 60, crate::HEVC_QUALITY).unwrap();
            write(writer, &path, &frames);

            assert_eq!(probe(&path).unwrap().video_end(), MediaTime::new(1, 2));
            // The same Rec. 709 tags whichever the codec, so neither reads washed out.
            assert_eq!(
                tags(&path),
                (
                    sub_type.to_owned(),
                    ["ITU_R_709_2", "ITU_R_709_2", "ITU_R_709_2"].map(str::to_owned)
                )
            );
            // The header leads the samples: a browser or a chat app plays it before the end.
            assert_eq!(top_level_boxes(&path), ["ftyp", "moov", "mdat"]);
        }
    }

    #[test]
    fn refuses_a_frame_no_h264_encoder_takes() {
        let dir = crate::test_dir::tempdir().unwrap();
        let refused = AvWriter::screen(
            &dir.path().join("wide.mp4"),
            ScreenCodec::H264,
            (8_192, 4_320),
            60,
            crate::HEVC_QUALITY,
        );
        assert!(refused.is_err(), "an error, not an Objective-C exception");
    }

    /// Text-like marks scrolling a third of a page a frame: nearly every pixel changes.
    fn busy_frames(
        (width, height): (usize, usize),
        count: usize,
    ) -> Vec<CFRetained<objc2_core_media::CMSampleBuffer>> {
        (0..count)
            .map(|index| {
                let buffer = bgra(width, height, |x, y| {
                    let line = y + index * 24;
                    let mark = (x.wrapping_mul(2_654_435_761) ^ line.wrapping_mul(40_503)) >> 7;
                    if x % 8 < 6 && line % 18 < 10 && mark % 3 == 0 {
                        [34, 30, 30, 255]
                    } else {
                        [245, 245, 245, 255]
                    }
                });
                sample(&buffer, index)
            })
            .collect()
    }

    /// On the hardware encoders, [`peak_bit_rate`]'s ceiling holds a picture that would spend
    /// far more at constant quality. A machine without them (a virtual one) skips the check:
    /// the software encoders take the same settings and keep their own counsel.
    #[test]
    fn a_busy_picture_stays_under_the_rate_ceiling_on_the_hardware_encoders() {
        const SIZE: (u32, u32) = (1_280, 720);
        const SECONDS: u64 = 2;
        let dir = crate::test_dir::tempdir().unwrap();
        let ceiling = peak_bit_rate(SIZE.0, SIZE.1, crate::HEVC_QUALITY);
        assert_eq!(ceiling, 7_996_800);
        let mut frames = None;
        for codec in [ScreenCodec::H264, ScreenCodec::Hevc] {
            let mut rates = [0, 0];
            for (rate, peak_bits) in rates.iter_mut().zip([None, Some(ceiling)]) {
                let path = dir.path().join(format!("{codec:?}-{peak_bits:?}.mp4"));
                let encoding = Encoding {
                    peak_bits,
                    hardware_only: true,
                };
                let Ok(writer) =
                    AvWriter::screen_with(&path, codec, SIZE, 60, crate::HEVC_QUALITY, encoding)
                else {
                    eprintln!("skipped: no hardware {codec:?} encoder");
                    return;
                };
                let frames = frames.get_or_insert_with(|| {
                    busy_frames((SIZE.0 as usize, SIZE.1 as usize), 60 * SECONDS as usize)
                });
                *rate = write(writer, &path, frames) * 8 / SECONDS;
            }
            let [free, capped] = rates;
            eprintln!("{codec:?} at {SIZE:?}: {free} bit/s free, {capped} under {ceiling}");
            assert!(
                free > u64::from(ceiling) * 5 / 4,
                "{codec:?}: the picture is busy enough to need a ceiling ({free} bit/s)"
            );
            assert!(
                capped <= u64::from(ceiling),
                "{codec:?}: {capped} bit/s is over the {ceiling} bit/s ceiling"
            );
        }
    }

    #[test]
    fn the_rate_ceiling_grows_with_the_picture_and_the_quality() {
        let high = crate::HEVC_QUALITY;
        // 16 Mbit/s at 1440p and 24 Mbit/s at 4K, to the megabit.
        assert_eq!(peak_bit_rate(2_560, 1_440, high) / 1_000_000, 15);
        assert_eq!(peak_bit_rate(3_840, 2_160, high) / 1_000_000, 23);
        assert_eq!(peak_bit_rate(5_120, 2_880, high) / 1_000_000, 31);
        // A Retina area the size of a terminal window.
        assert_eq!(peak_bit_rate(2_452, 1_326, high) / 1_000_000, 15);
        // Medium and Low are half and a fifth of High's.
        assert_eq!(peak_bit_rate(2_560, 1_440, 0.5) / 100_000, 81);
        assert_eq!(peak_bit_rate(2_560, 1_440, 0.3) / 100_000, 31);
        // Never so low a small picture breaks up, nor past what a chat app takes.
        assert_eq!(peak_bit_rate(320, 200, 0.3), 1_500_000);
        assert_eq!(peak_bit_rate(8_192, 4_320, 1.0), 40_000_000);
    }
}
