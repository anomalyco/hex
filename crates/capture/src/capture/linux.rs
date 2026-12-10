//! Linux capture: the screen-cast portal picks the screen or window and hands over a PipeWire
//! stream, VA-API scales and encodes it on the GPU (`crate::linux`), and `ffmpeg` muxes the
//! movie. Wayland gives an app no global pointer, key state, window list, or synthetic input,
//! so those answer nothing here: the host (Hex) owns shortcuts and pasting, and the portal's
//! own picker stands in for the window list. On X11 the screen and an area are read from the
//! X server itself (`crate::linux::x11`: MIT-SHM, the pointer from XFixes) and encoded with
//! x264, so desktops without a ScreenCast backend (i3) record too; a window still needs the
//! portal's picker.
//!
//! Frames are pixels; a recording is never upscaled (`MAX_CAPTURE_SCALE`).

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use super::{CANDIDATE_EDGE, Sampler};
use crate::linux::egl::{self, Reader};
use crate::linux::media::{FPS, Writer};
use crate::linux::pipewire::{self, Frame, PixelFormat, Stream, VideoFormat};
use crate::linux::portal::{self, Source};
use crate::linux::vaapi::Encoder;
use crate::log::scrawl_log;
use crate::model::{CaptureMode, RgbaFrame, TargetFrame, TargetInfo};

pub const MAX_CAPTURE_SCALE: f64 = 1.0;

/// How long a started stream may take to agree on a format.
const FORMAT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long after agreeing a format to wait for the stream to allocate buffers and stream.
const BUFFERS_TIMEOUT: Duration = Duration::from_secs(1);
/// Long edges of the movie: a screen, and a window.
const SCREEN_EDGE: u32 = 2560;
const WINDOW_EDGE: u32 = 1920;

pub fn main_display_id() -> u32 {
    0
}

/// The portal asks when a capture starts; there is nothing to grant ahead of time.
pub fn screen_capture_granted() -> bool {
    true
}

pub fn screen_capture_usable(_probe: bool) -> bool {
    true
}

pub fn screen_capture_probe() -> Result<(u32, u32), String> {
    Err("the screen is picked through the desktop's portal when a capture starts".into())
}

pub fn request_screen_capture() {}

pub fn accessibility_granted() -> bool {
    true
}

pub fn modifier_flags() -> u64 {
    0
}

pub fn held_modifiers() -> crate::hosted_input::Modifiers {
    crate::hosted_input::Modifiers::default()
}

pub fn record_external_frontmost_app() {}

pub fn ensure_external_app_active() {}

pub fn frontmost_external_pid() -> Option<i32> {
    None
}

pub fn frontmost_app_info() -> Option<(i32, String, Option<String>)> {
    None
}

pub fn current_mouse_screen() -> Option<[f32; 2]> {
    None
}

pub fn discover_target(window_query: Option<&str>) -> TargetInfo {
    discover_target_at(window_query, None)
}

/// A screen; which one is the portal's question. The frame is a placeholder until the stream
/// reports its size.
pub fn discover_target_at(_window_query: Option<&str>, _point: Option<[f64; 2]>) -> TargetInfo {
    TargetInfo {
        mode: CaptureMode::Display,
        app: None,
        bundle_id: None,
        window_title: None,
        window_id: None,
        display_id: 0,
        frame: TargetFrame {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
            scale: 1.0,
        },
    }
}

/// The portal picks windows itself.
pub fn list_selectable_windows() -> Vec<TargetInfo> {
    Vec::new()
}

pub(super) fn raw_windows_now() -> Vec<crate::windows::RawWindow> {
    Vec::new()
}

pub(super) fn is_helper_process(_pid: i32) -> bool {
    false
}

pub fn wait_for_modifiers_released(_max_wait_ms: u64) {}

/// Hex pastes through its own Linux paste path.
pub fn post_synthetic_cmd_v() {}

// MARK: Recording

/// `(width, height)` with the long edge at most `edge`, both multiples of `step`.
fn fit(width: u32, height: u32, edge: u32, step: u32) -> (u32, u32) {
    let long = width.max(height).max(1);
    if long <= edge {
        return (
            (width / step * step).max(step),
            (height / step * step).max(step),
        );
    }
    let scale = f64::from(edge) / f64::from(long);
    let round = |v: u32| (((f64::from(v) * scale).round() as u32) / step * step).max(step);
    (round(width), round(height))
}

/// How the recorder turns stream frames into the movie.
enum Encoding {
    /// On the GPU: imported, scaled and encoded there.
    Hardware {
        encoder: Box<Encoder>,
        movie: Writer,
    },
    /// On the CPU, through x264: the frame copied out of the stream.
    Software {
        pixels: Vec<u8>,
        movie: Option<Writer>,
        /// Why the GPU couldn't encode, when it was tried.
        hardware: Option<String>,
        /// Reads tiled GPU buffers back as rows, made at the first one.
        readback: Option<Box<Reader>>,
    },
}

/// The recorded screen's size in pixels while a screen recording runs.
static RECORDED: std::sync::Mutex<Option<(u32, u32)>> = std::sync::Mutex::new(None);

/// The pixel size of the screen being recorded, once its stream started:
/// a host drawing over the screen in points divides it by the scale.
pub fn recorded_screen() -> Option<(u32, u32)> {
    *RECORDED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The recorded screen's size in the desktop's logical points, when the portal said so and it
/// shows the screen is scaled.
static RECORDED_POINTS: std::sync::Mutex<Option<(f64, f64)>> = std::sync::Mutex::new(None);

/// The output the portal says it records, by its connector name (`mapping_id`, such as
/// `DP-3`), while a screen recording runs. Only some portals name it, and only for a monitor
/// pick; a window has no output.
static RECORDED_OUTPUT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The size of the screen being recorded in the desktop's logical points, as the screen-cast
/// portal reported it (Wayland).
pub fn recorded_screen_points() -> Option<(f64, f64)> {
    *RECORDED_POINTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The Wayland output the portal records, by connector name, while a screen recording runs.
pub fn recorded_output() -> Option<String> {
    RECORDED_OUTPUT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

fn logical_screen(size: Option<(i32, i32)>, pixels: (u32, u32)) -> Option<(f64, f64)> {
    let (width, height) = size?;
    let (width, height) = (f64::from(width), f64::from(height));
    let (pixel_width, pixel_height) = (f64::from(pixels.0), f64::from(pixels.1));
    if width <= 0.0 || height <= 0.0 || width >= pixel_width || height >= pixel_height {
        return None;
    }
    let (sx, sy) = (pixel_width / width, pixel_height / height);
    ((sx - sy).abs() <= 0.02 * sx).then_some((width, height))
}

pub(super) fn run_sampler(sampler: Sampler) -> Option<super::Movie> {
    let recorded = record(&sampler);
    *RECORDED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    *RECORDED_POINTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    *RECORDED_OUTPUT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    match recorded {
        Ok(movie) => movie,
        Err(error) => {
            scrawl_log(format!("Screen capture failed: {error:#}"));
            *sampler
                .failure
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(format!("{error:#}"));
            None
        }
    }
}

fn record(sampler: &Sampler) -> Result<Option<super::Movie>> {
    let source = match sampler.target.mode {
        CaptureMode::Window => Source::Window,
        _ => Source::Screen,
    };
    let x11 = crate::linux::x11::session();
    if x11 && source == Source::Screen {
        return record_x11(sampler);
    }
    let portal = pipewire::available()
        .and_then(|()| portal::start(source, &sampler.stopping, &sampler.portal_token));
    let mut cast = match portal {
        Ok(cast) => cast,
        Err(error) if x11 => bail!(
            "recording a window on X11 needs the desktop's ScreenCast portal ({error:#}); record the screen or an area instead"
        ),
        Err(error) => return Err(error),
    };
    let remote = cast
        .remote
        .take()
        .context("the portal opened no PipeWire remote")?;
    let mut stream = Stream::connect(remote, cast.node)?;
    let mut asked = Instant::now();
    let mut tiled_offered = false;
    let mut shared_memory_offered = false;
    let mut agreed: Option<Instant> = None;
    let mut format = loop {
        let now = stream.format();
        if let Some(why) = stream.ended() {
            // Some portals agree to a DMA-BUF format but only allocate shared memory.
            if !shared_memory_offered
                && !tiled_offered
                && stream.format().is_some_and(|format| format.dmabuf)
                && refused_buffers(&why)
            {
                shared_memory_offered = true;
                scrawl_log(format!(
                    "The screen stream could not allocate DMA-BUFs ({why}); offering shared memory only"
                ));
                stream.offer_shared_memory()?;
                asked = Instant::now();
                agreed = None;
                continue;
            }
            if !tiled_offered && refused_formats(&why) {
                tiled_offered = true;
                match egl::tiled_modifiers() {
                    Ok(tiled) if tiled.iter().any(|(_, modifiers)| !modifiers.is_empty()) => {
                        let layouts: usize = tiled.iter().map(|(_, m)| m.len()).sum();
                        scrawl_log(format!(
                            "The screen stream refused linear and shared-memory buffers ({why}); offering {layouts} tiled layouts the GPU reads back"
                        ));
                        stream.offer_tiled(&tiled)?;
                        asked = Instant::now();
                        continue;
                    }
                    Ok(_) => scrawl_log("No GPU reads back tiled screen buffers"),
                    Err(error) => scrawl_log(format!("GPU readback unavailable: {error:#}")),
                }
            }
            bail!("{why}");
        }
        // Buffers are allocated after the format is agreed: wait for streaming so a failed
        // allocation can still be retried, but never long on a producer that stays paused.
        if let Some(format) = now {
            let at = *agreed.get_or_insert_with(Instant::now);
            if stream.streaming() || at.elapsed() > BUFFERS_TIMEOUT {
                break format;
            }
        }
        if sampler.stopping.load(Ordering::Acquire) {
            return Ok(None);
        }
        if asked.elapsed() > FORMAT_TIMEOUT {
            bail!("the screen stream never started");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    if source == Source::Screen {
        *RECORDED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some((format.width, format.height));
        let points = logical_screen(cast.size, (format.width, format.height));
        scrawl_log(format!(
            "Screen size from the portal: {:?}, in points: {points:?}, output: {:?}",
            cast.size, cast.mapping_id
        ));
        *RECORDED_POINTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = points;
        *RECORDED_OUTPUT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = cast.mapping_id.clone();
    }
    let edge = if source == Source::Window {
        WINDOW_EDGE
    } else {
        SCREEN_EDGE
    };
    let out = fit(format.width, format.height, edge, 2);
    let small_edge = (CANDIDATE_EDGE as u32).max(out.0.max(out.1).div_ceil(4));
    let small = fit(out.0, out.1, small_edge, 2);
    scrawl_log(format!(
        "Recording {}x{} of {}x{} ({:?}, {:?}, {})",
        out.0,
        out.1,
        format.width,
        format.height,
        source,
        format.pixel,
        if format.dmabuf {
            format!("DMA-BUF, modifier {:#x}", format.modifier)
        } else {
            "shared memory".to_owned()
        }
    ));
    let path = sampler.video_output_path.clone();
    let mut encoding = start_encoding(&format, out, small, path.as_deref());
    crate::log::start_metric("sck_ready_ms", sampler.started_at);

    let tick = Duration::from_secs(1) / FPS;
    let mut seen = format;
    let mut first: Option<(Instant, u64)> = None;
    let mut written = 0_u64;
    let mut have_frame = false;
    let mut last_sample: Option<Instant> = None;
    let mut failed = false;
    while !sampler.stopping.load(Ordering::Acquire) {
        if let Some(why) = stream.ended() {
            scrawl_log(format!("The screen stream stopped: {why}"));
            break;
        }
        follow_format(
            stream.format(),
            &mut seen,
            &mut format,
            matches!(encoding, Encoding::Software { .. }),
        );
        let newest = stream.newest();
        let evicted = stream.take_evicted_fds();
        if !evicted.is_empty()
            && let Encoding::Hardware { encoder, .. } = &mut encoding
        {
            encoder.evict_fds(&evicted);
        }
        let mut fresh_frame = false;
        if let Some(frame) = newest {
            let mut loaded = load(&mut encoding, &frame, &format);
            let refused = match (&loaded, &encoding) {
                (Err(error), Encoding::Hardware { .. }) if !have_frame => {
                    Some(format!("{error:#}"))
                }
                _ => None,
            };
            if let Some(why) = refused {
                scrawl_log(format!(
                    "Hardware encoding refused the screen buffer, encoding on the CPU: {why}"
                ));
                drop(std::mem::replace(
                    &mut encoding,
                    Encoding::Software {
                        pixels: Vec::new(),
                        movie: None,
                        hardware: None,
                        readback: None,
                    },
                ));
                encoding = software_encoding(&format, out, path.as_deref(), Some(why));
                loaded = load(&mut encoding, &frame, &format);
            }
            match loaded {
                Ok(()) => {
                    have_frame = true;
                    fresh_frame = true;
                }
                Err(error) if !have_frame => {
                    return Err(error.context("could not record the screen"));
                }
                Err(error) if !failed => {
                    scrawl_log(format!("Recording frame failed: {error:#}"));
                    failed = true;
                }
                Err(_) => {}
            }
        }
        if have_frame && !failed {
            let (start, _) = *first.get_or_insert_with(|| {
                (
                    Instant::now(),
                    sampler.started_at.elapsed().as_millis() as u64,
                )
            });
            match &encoding {
                Encoding::Hardware { .. } => {
                    let due = (start.elapsed().as_secs_f64() * f64::from(FPS)) as u64 + 1;
                    // Bound duplicate-frame catch-up (e.g. after suspend/resume) to at most 2 s
                    // and stop promptly when `sampler.stopping` is raised.
                    let max_catchup = u64::from(FPS) * 2;
                    if due.saturating_sub(written) > max_catchup {
                        written = due - max_catchup;
                    }
                    while written < due && !sampler.stopping.load(Ordering::Acquire) {
                        if let Err(error) = encode(&mut encoding) {
                            scrawl_log(format!("Encoding failed: {error:#}"));
                            failed = true;
                            break;
                        }
                        written += 1;
                    }
                }
                Encoding::Software { .. } if fresh_frame => {
                    if let Err(error) = encode(&mut encoding) {
                        scrawl_log(format!("Encoding failed: {error:#}"));
                        failed = true;
                    } else {
                        written += 1;
                    }
                }
                Encoding::Software { .. } => {}
            }
        }
        let urgent = sampler.urgent.swap(false, Ordering::AcqRel);
        let interval = sampler
            .frames
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .interval();
        if have_frame && (urgent || last_sample.is_none_or(|at| at.elapsed() >= interval)) {
            last_sample = Some(Instant::now());
            let t_ms = sampler.started_at.elapsed().as_millis() as u64;
            if let Some(frame) = candidate(&mut encoding, &format, small, t_ms) {
                sampler
                    .frames
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(frame, urgent);
            }
        }
        std::thread::park_timeout(tick / 2);
    }
    if have_frame && !failed && matches!(encoding, Encoding::Software { .. }) {
        let _ = encode(&mut encoding);
    }
    if let Some((start, _)) = first {
        scrawl_log(format!(
            "Recorded {written} frames in {} ms",
            start.elapsed().as_millis()
        ));
    }
    let ended = stream.ended();
    drop(stream);
    drop(cast);
    let movie = match encoding {
        Encoding::Hardware { encoder, movie } => {
            drop(encoder);
            Some(movie)
        }
        Encoding::Software { movie, .. } => movie,
    };
    let no_frames = first.is_none();
    if no_frames && path.is_some() {
        scrawl_log("The screen stream gave no frame to record");
    }
    let (Some(movie), Some(path), Some((_, offset_ms))) = (movie, path, first) else {
        if no_frames {
            match ended {
                Some(why) => bail!("the screen sharing stream sent no frames ({why})"),
                None => bail!("the screen sharing stream sent no frames"),
            }
        }
        return Ok(None);
    };
    movie.finish()?;
    Ok(Some(super::Movie::written(path, offset_ms)))
}

fn refused_formats(why: &str) -> bool {
    why.contains("no more input formats") || why.contains("no more output formats")
}

/// Whether PipeWire failed to allocate the agreed buffers (no buffer type both sides take).
fn refused_buffers(why: &str) -> bool {
    why.contains("alloc buffers")
}

fn follow_format(
    now: Option<VideoFormat>,
    seen: &mut VideoFormat,
    format: &mut VideoFormat,
    software: bool,
) {
    let Some(now) = now.filter(|now| now != seen) else {
        return;
    };
    *seen = now;
    let same_frames = (now.pixel, now.width, now.height, now.dmabuf)
        == (format.pixel, format.width, format.height, format.dmabuf);
    if same_frames && software {
        scrawl_log(format!(
            "The screen's buffers changed layout: modifier {:#x}",
            now.modifier
        ));
        *format = now;
    } else {
        scrawl_log(format!(
            "The screen stream changed format mid-recording ({now:?}); keeping {format:?}"
        ));
    }
}

fn record_x11(sampler: &Sampler) -> Result<Option<super::Movie>> {
    use crate::linux::x11::{Grabber, Rect};
    let area = (sampler.target.mode == CaptureMode::Region).then(|| {
        let f = sampler.target.frame;
        let scale = f.scale.max(1.0);
        Rect {
            x: (f.x * scale).round() as i16,
            y: (f.y * scale).round() as i16,
            width: (f.width * scale).round().clamp(2.0, f64::from(u16::MAX)) as u16,
            height: (f.height * scale).round().clamp(2.0, f64::from(u16::MAX)) as u16,
        }
    });
    let mut grabber = Grabber::open(area).context("could not read the X11 screen")?;
    let rect = grabber.rect;
    let format = VideoFormat {
        pixel: PixelFormat::Bgrx,
        width: u32::from(rect.width),
        height: u32::from(rect.height),
        dmabuf: false,
        modifier: pipewire::MODIFIER_LINEAR,
    };
    if area.is_none() {
        *RECORDED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some((format.width, format.height));
    }
    let out = fit(format.width, format.height, SCREEN_EDGE, 2);
    let small = fit(out.0, out.1, CANDIDATE_EDGE as u32, 2);
    let path = sampler.video_output_path.clone();
    let mut movie = match path.as_deref() {
        Some(path) => Some(
            Writer::x264(path, "bgr0", (format.width, format.height), out)
                .context("could not start ffmpeg's x264 encoder")?,
        ),
        None => None,
    };
    scrawl_log(format!(
        "Recording {}x{} of {}x{} at {},{} (X11)",
        out.0, out.1, format.width, format.height, rect.x, rect.y
    ));
    crate::log::start_metric("sck_ready_ms", sampler.started_at);
    let start = Instant::now();
    let offset_ms = sampler.started_at.elapsed().as_millis() as u64;
    let mut last_sample: Option<Instant> = None;
    let mut grabs = 0_u64;
    while !sampler.stopping.load(Ordering::Acquire) {
        let tick_index = (start.elapsed().as_nanos() as u64 * u64::from(FPS)) / 1_000_000_000;
        let pixels = grabber
            .grab()
            .context("the X server stopped giving the screen")?;
        grabs += 1;
        if let Some(movie) = &mut movie {
            std::io::Write::write_all(movie, pixels).context("ffmpeg stopped taking frames")?;
        }
        let urgent = sampler.urgent.swap(false, Ordering::AcqRel);
        let interval = sampler
            .frames
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .interval();
        if urgent || last_sample.is_none_or(|at| at.elapsed() >= interval) {
            last_sample = Some(Instant::now());
            let t_ms = sampler.started_at.elapsed().as_millis() as u64;
            if let Some(frame) = sample_rgba(pixels, &format, small, t_ms) {
                sampler
                    .frames
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(frame, urgent);
            }
        }
        let next_ns = ((tick_index + 1) * 1_000_000_000).div_ceil(u64::from(FPS));
        let next = start + Duration::from_nanos(next_ns);
        std::thread::park_timeout(next.saturating_duration_since(Instant::now()));
    }
    if grabs > 0
        && let Some(movie) = &mut movie
        && let Ok(pixels) = grabber.grab()
    {
        let _ = std::io::Write::write_all(movie, pixels);
        grabs += 1;
    }
    scrawl_log(format!(
        "Recorded {grabs} frames in {} ms (X11)",
        start.elapsed().as_millis()
    ));
    let Some(movie) = movie else {
        return Ok(None);
    };
    let Some(path) = path else {
        return Ok(None);
    };
    movie.finish()?;
    Ok(Some(super::Movie::written(path, offset_ms)))
}

fn start_encoding(
    format: &VideoFormat,
    out: (u32, u32),
    small: (u32, u32),
    path: Option<&std::path::Path>,
) -> Encoding {
    let mut unavailable = None;
    if format.dmabuf
        && let Some(path) = path
    {
        let hardware = Encoder::new(
            (format.width, format.height),
            (format.pixel, format.modifier),
            out,
            small,
        )
        .and_then(|encoder| Ok((encoder, Writer::h264(path)?)));
        match hardware {
            Ok((encoder, movie)) => {
                return Encoding::Hardware {
                    encoder: Box::new(encoder),
                    movie,
                };
            }
            Err(error) => {
                scrawl_log(format!("Hardware encoding unavailable: {error:#}"));
                unavailable = Some(format!("{error:#}"));
            }
        }
    }
    software_encoding(format, out, path, unavailable)
}

fn software_encoding(
    format: &VideoFormat,
    out: (u32, u32),
    path: Option<&std::path::Path>,
    hardware: Option<String>,
) -> Encoding {
    let pixel = match format.pixel {
        PixelFormat::Bgrx => "bgr0",
        PixelFormat::Rgbx => "rgb0",
        PixelFormat::Bgra => "bgra",
        PixelFormat::Rgba => "rgba",
    };
    let movie = path.and_then(|path| {
        Writer::x264(path, pixel, (format.width, format.height), out)
            .inspect_err(|error| scrawl_log(format!("Software encoding unavailable: {error:#}")))
            .ok()
    });
    Encoding::Software {
        pixels: Vec::new(),
        movie,
        hardware,
        readback: None,
    }
}

fn load(encoding: &mut Encoding, frame: &Frame, format: &VideoFormat) -> Result<()> {
    match encoding {
        Encoding::Hardware { encoder, .. } => encoder.load(frame),
        Encoding::Software {
            pixels,
            hardware,
            readback,
            ..
        } => {
            let row = format.width as usize * 4;
            pixels.resize(row * format.height as usize, 0);
            let with_why = |error: anyhow::Error| match hardware.as_deref() {
                None => error,
                Some(why) => error.context(format!("hardware encoding is unavailable: {why}")),
            };
            if frame.dmabuf && format.modifier != pipewire::MODIFIER_LINEAR {
                let reader = readback.get_or_insert_with(Box::default);
                return reader.read(frame, format, pixels).map_err(|error| {
                    with_why(error.context(format!(
                        "could not read back the screen's tiled GPU buffer (modifier {:#x})",
                        format.modifier
                    )))
                });
            }
            let rows = frame.rows(row, format.height as usize).map_err(with_why)?;
            if frame.dmabuf {
                pipewire::sync_dmabuf(frame.fd, true);
            }
            for y in 0..format.height as usize {
                let src =
                    unsafe { std::slice::from_raw_parts(rows.add(y * frame.stride as usize), row) };
                pixels[y * row..(y + 1) * row].copy_from_slice(src);
            }
            if frame.dmabuf {
                pipewire::sync_dmabuf(frame.fd, false);
            }
            Ok(())
        }
    }
}

fn encode(encoding: &mut Encoding) -> Result<()> {
    match encoding {
        Encoding::Hardware { encoder, movie } => encoder.encode(movie),
        Encoding::Software { pixels, movie, .. } => match movie {
            Some(movie) => Ok(std::io::Write::write_all(movie, pixels)?),
            None => Ok(()),
        },
    }
}

fn candidate(
    encoding: &mut Encoding,
    format: &VideoFormat,
    size: (u32, u32),
    t_ms: u64,
) -> Option<RgbaFrame> {
    match encoding {
        Encoding::Hardware { encoder, .. } => {
            let (w, h, rgba) = encoder.small_rgba()?;
            Some(RgbaFrame::new(t_ms, w, h, rgba))
        }
        Encoding::Software { pixels, .. } => sample_rgba(pixels, format, size, t_ms),
    }
}

fn sample_rgba(
    pixels: &[u8],
    format: &VideoFormat,
    (width, height): (u32, u32),
    t_ms: u64,
) -> Option<RgbaFrame> {
    if pixels.len() < format.width as usize * format.height as usize * 4 {
        return None;
    }
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        let sy = (u64::from(y) * u64::from(format.height) / u64::from(height)) as usize;
        for x in 0..width {
            let sx = (u64::from(x) * u64::from(format.width) / u64::from(width)) as usize;
            let at = (sy * format.width as usize + sx) * 4;
            let p = &pixels[at..at + 4];
            if format.pixel.bgr() {
                rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
            } else {
                rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
    }
    Some(RgbaFrame::new(t_ms, width, height, rgba))
}

#[cfg(test)]
mod tests {
    use super::{SCREEN_EDGE, WINDOW_EDGE, fit, logical_screen};
    use crate::linux::media::x264_preset;

    #[test]
    fn a_fractionally_scaled_screen_keeps_its_logical_size() {
        assert_eq!(
            logical_screen(Some((2560, 1440)), (3840, 2160)),
            Some((2560.0, 1440.0))
        );
        assert_eq!(
            logical_screen(Some((1920, 1080)), (2560, 1440)),
            Some((1920.0, 1080.0))
        );
        assert_eq!(logical_screen(None, (3840, 2160)), None);
        assert_eq!(logical_screen(Some((3840, 2160)), (3840, 2160)), None);
        assert_eq!(logical_screen(Some((1440, 2560)), (3840, 2160)), None);
        assert_eq!(logical_screen(Some((0, 0)), (3840, 2160)), None);
    }

    #[test]
    fn only_a_new_buffer_layout_is_followed_on_the_cpu() {
        use crate::linux::pipewire::{MODIFIER_LINEAR, PixelFormat, VideoFormat};
        let first = VideoFormat {
            pixel: PixelFormat::Bgrx,
            width: 1920,
            height: 1080,
            dmabuf: true,
            modifier: 0x0300_0000_0060_6014,
        };
        let relaid = VideoFormat {
            modifier: 0x0300_0000_0060_6015,
            ..first
        };
        let (mut seen, mut format) = (first, first);
        super::follow_format(Some(relaid), &mut seen, &mut format, true);
        assert_eq!(format, relaid);
        let (mut seen, mut format) = (first, first);
        super::follow_format(Some(relaid), &mut seen, &mut format, false);
        assert_eq!((format, seen), (first, relaid));
        let resized = VideoFormat {
            width: 1280,
            modifier: MODIFIER_LINEAR,
            ..first
        };
        super::follow_format(Some(resized), &mut seen, &mut format, true);
        assert_eq!(format, first);
    }

    #[test]
    fn only_a_format_refusal_offers_tiled_buffers() {
        assert!(super::refused_formats("no more input formats"));
        assert!(!super::refused_formats("the screen stream ended"));
    }

    #[test]
    fn only_a_buffer_allocation_failure_retries_shared_memory() {
        assert!(super::refused_buffers(
            "error alloc buffers: Invalid argument"
        ));
        assert!(!super::refused_buffers("no more input formats"));
        assert!(!super::refused_buffers("the screen stream ended"));
    }

    #[test]
    fn output_sizes_stay_exact_even_dimensions_without_16px_truncation() {
        assert_eq!(fit(1920, 1080, SCREEN_EDGE, 2), (1920, 1080));
        assert_eq!(fit(2560, 1440, SCREEN_EDGE, 2), (2560, 1440));
        assert_eq!(fit(3840, 2160, SCREEN_EDGE, 2), (2560, 1440));
        assert_eq!(fit(1915, 1043, WINDOW_EDGE, 2), (1914, 1042));
    }

    #[test]
    fn cpu_x264_uses_superfast_up_to_1440p_and_ultrafast_above() {
        assert_eq!(x264_preset((1920, 1080), (1920, 1080)), "superfast");
        assert_eq!(x264_preset((2560, 1440), (2560, 1440)), "superfast");
        assert_eq!(x264_preset((1440, 2560), (1440, 2560)), "superfast");
        assert_eq!(x264_preset((2560, 1600), (2560, 1600)), "ultrafast");
        assert_eq!(x264_preset((3840, 2160), (2560, 1440)), "ultrafast");
    }
}
