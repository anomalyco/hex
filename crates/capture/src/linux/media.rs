//! Movies on Linux through the `ffmpeg` and `ffprobe` executables: muxing the hardware
//! encoder's H.264 into `recording.mp4`, the software encoder (x264) when the GPU can't encode,
//! and reading frames, sizes and audio back for the pipeline. Nothing here links FFmpeg.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use crate::helper::{FrameTimes, Probe};
use crate::model::RgbaFrame;

/// The recorder's frame rate: a constant-rate movie, the newest screen frame repeated.
pub const FPS: u32 = 60;

/// Up to 1440p (`2560×1440`), `x264` runs `superfast` at 60 fps; larger frames use `ultrafast`.
const MAX_SUPERFAST_PIXELS: u64 = 2560 * 1440;

pub(crate) fn x264_preset(size: (u32, u32), out: (u32, u32)) -> &'static str {
    let pixels = u64::from(size.0.max(out.0)) * u64::from(size.1.max(out.1));
    if pixels <= MAX_SUPERFAST_PIXELS {
        "superfast"
    } else {
        "ultrafast"
    }
}

fn ffmpeg() -> Command {
    let mut command = Command::new("ffmpeg");
    command.args(["-hide_banner", "-nostats", "-loglevel", "error"]);
    command
}

fn spawn(mut command: Command) -> Result<Child> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("Linux captures need ffmpeg (install the ffmpeg package)")
}

fn wait_bounded(child: &mut Child, timeout: Duration) -> std::io::Result<Option<ExitStatus>> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// A running `ffmpeg` that writes a movie from what its stdin receives.
pub struct Writer {
    child: Child,
    stdin: Option<ChildStdin>,
    errors: Option<JoinHandle<String>>,
}

impl Writer {
    /// Muxes an H.264 Annex B stream at [`FPS`] into `movie`, without re-encoding.
    pub fn h264(movie: &Path) -> Result<Self> {
        let mut command = ffmpeg();
        command
            .args(["-f", "h264", "-framerate", &FPS.to_string(), "-i", "pipe:0"])
            .args(["-c", "copy", "-movflags", "+faststart", "-y"])
            .arg(movie);
        Self::start(command)
    }

    /// Encodes raw 32-bit frames (`bgr0`, `rgb0`, …) of `size` with x264, scaled to `out`.
    pub fn x264(movie: &Path, pixel: &str, size: (u32, u32), out: (u32, u32)) -> Result<Self> {
        let vf = if size == out {
            format!("format=yuv420p,fps={FPS}")
        } else {
            format!(
                "scale={}:{}:flags=fast_bilinear,format=yuv420p,fps={FPS}",
                out.0, out.1
            )
        };
        let preset = x264_preset(size, out);
        let mut command = ffmpeg();
        command
            .args(["-use_wallclock_as_timestamps", "1"])
            .args(["-f", "rawvideo", "-pix_fmt", pixel])
            .args(["-video_size", &format!("{}x{}", size.0, size.1)])
            .args(["-i", "pipe:0"])
            .args(["-vf", &vf])
            .args(["-c:v", "libx264", "-preset", preset, "-crf", "24"])
            .args(["-movflags", "+faststart", "-y"])
            .arg(movie);
        Self::start(command)
    }

    fn start(command: Command) -> Result<Self> {
        let mut child = spawn(command)?;
        let stdin = child.stdin.take();
        if let Some(ref stdin) = stdin {
            use std::os::fd::AsRawFd as _;
            unsafe { libc::fcntl(stdin.as_raw_fd(), libc::F_SETPIPE_SZ, 1 << 20) };
        }
        // Drain stderr concurrently so ffmpeg warnings never block while stdin writes frames.
        let errors = child.stderr.take().map(|mut stderr| {
            std::thread::spawn(move || {
                let mut text = String::new();
                let _ = stderr.read_to_string(&mut text);
                text
            })
        });
        Ok(Self {
            child,
            stdin,
            errors,
        })
    }

    /// Closes the input and waits (bounded) for the movie to be written.
    pub fn finish(mut self) -> Result<()> {
        drop(self.stdin.take());
        let status = wait_bounded(&mut self.child, Duration::from_secs(30))?
            .context("ffmpeg timed out finishing the recording")?;
        let errors = self
            .errors
            .take()
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        ensure!(status.success(), "ffmpeg failed: {}", errors.trim());
        Ok(())
    }
}

impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match &mut self.stdin {
            Some(stdin) => stdin.write(bytes),
            None => Err(std::io::ErrorKind::BrokenPipe.into()),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stdin.as_mut().map_or(Ok(()), Write::flush)
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = wait_bounded(&mut self.child, Duration::from_secs(2));
        if let Some(errors) = self.errors.take() {
            let _ = errors.join();
        }
    }
}

fn output(command: &mut Command, timeout: Duration) -> Result<Vec<u8>> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Linux captures need ffmpeg (install the ffmpeg package)")?;
    let mut stdout = child.stdout.take().context("no ffmpeg stdout")?;
    let mut stderr = child.stderr.take().context("no ffmpeg stderr")?;
    let out_reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let err_reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let status = wait_bounded(&mut child, timeout)?.context("ffmpeg timed out")?;
    let bytes = out_reader.join().unwrap_or_default();
    let errors = err_reader.join().unwrap_or_default();
    ensure!(status.success(), "{}", errors.trim());
    Ok(bytes)
}

pub fn probe(movie: &Path) -> Result<Probe> {
    #[derive(serde::Deserialize)]
    struct Stream {
        codec_type: String,
        #[serde(default)]
        width: u32,
        #[serde(default)]
        height: u32,
        #[serde(default)]
        avg_frame_rate: String,
    }
    #[derive(serde::Deserialize)]
    struct Format {
        #[serde(default)]
        duration: String,
    }
    #[derive(serde::Deserialize)]
    struct Probed {
        streams: Vec<Stream>,
        format: Format,
    }
    let json = output(
        Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-print_format",
                "json",
                "-show_streams",
                "-show_format",
            ])
            .arg(movie),
        Duration::from_secs(30),
    )?;
    let probed: Probed = serde_json::from_slice(&json)?;
    let video = probed.streams.iter().find(|s| s.codec_type == "video");
    let fps = video
        .and_then(|v| v.avg_frame_rate.split_once('/'))
        .and_then(|(n, d)| {
            Some(n.parse::<f64>().ok()? / d.parse::<f64>().ok().filter(|d| *d > 0.0)?)
        })
        .unwrap_or(0.0);
    Ok(Probe {
        duration_ms: (probed.format.duration.parse::<f64>().unwrap_or(0.0) * 1000.0) as u64,
        width: video.map_or(0, |v| v.width),
        height: video.map_or(0, |v| v.height),
        audio_tracks: probed
            .streams
            .iter()
            .filter(|s| s.codec_type == "audio")
            .count() as u32,
        fps,
    })
}

/// The size `max_edge` gives `(width, height)` (0 keeps it), even on both sides.
fn fit(width: u32, height: u32, max_edge: u32) -> (u32, u32) {
    let long = width.max(height).max(1);
    if max_edge == 0 || long <= max_edge {
        return (width & !1, height & !1);
    }
    let scale = f64::from(max_edge) / f64::from(long);
    (
        ((f64::from(width) * scale).round() as u32).max(2) & !1,
        ((f64::from(height) * scale).round() as u32).max(2) & !1,
    )
}

/// The frame on screen at `ms`: the last one that starts at or before it, the final frame held
/// past its end. A plain `-ss` seek returns the first frame starting at or after `ms` instead, so
/// a request between two frames showed the next one and a request after the last frame's start
/// decoded nothing. Seeking to the keyframe before `ms` keeps earlier frames (shifted to negative
/// times), `tpad` holds the final frame, and a 1 ms `fps` grid starting at 0 emits whichever
/// frame covers `ms`.
fn frame_at(movie: &Path, ms: u64, size: (u32, u32)) -> Result<Option<RgbaFrame>> {
    let expected = size.0 as usize * size.1 as usize * 4;
    let rgba = output(
        ffmpeg()
            .arg("-noaccurate_seek")
            .args(["-ss", &format!("{:.3}", ms as f64 / 1000.0), "-i"])
            .arg(movie)
            .args([
                "-frames:v",
                "1",
                "-vf",
                &format!(
                    "tpad=stop=-1:stop_mode=clone,fps=1000:start_time=0:round=up,scale={}:{}",
                    size.0, size.1
                ),
            ])
            .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]),
        Duration::from_secs(60),
    )?;
    if rgba.is_empty() {
        return Ok(None);
    }
    ensure!(rgba.len() == expected, "truncated frame at {ms} ms");
    Ok(Some(RgbaFrame::new(ms, size.0, size.1, rgba)))
}

pub fn frames(movie: &Path, times: FrameTimes, max_edge: u32) -> Result<Vec<RgbaFrame>> {
    let probed = probe(movie)?;
    ensure!(
        probed.width > 0 && probed.height > 0,
        "the movie has no video"
    );
    let size = fit(probed.width, probed.height, max_edge);
    let times: Vec<u64> = match times {
        FrameTimes::At(times) => times.to_vec(),
        FrameTimes::Every(ms) => (0..probed.duration_ms)
            .step_by(ms.max(1) as usize)
            .collect(),
    };
    if times.is_empty() {
        return Ok(Vec::new());
    }
    std::thread::scope(|scope| {
        let workers: Vec<_> = times
            .chunks(times.len().div_ceil(4).max(1))
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|&ms| {
                            let clamped = ms.min(probed.duration_ms.saturating_sub(1));
                            Ok(frame_at(movie, clamped, size)?.map(|mut f| {
                                f.t_ms = ms;
                                f
                            }))
                        })
                        .collect::<Result<Vec<_>>>()
                })
            })
            .collect();
        let mut out = Vec::with_capacity(times.len());
        for worker in workers {
            match worker.join() {
                Ok(frames) => out.extend(frames?.into_iter().flatten()),
                Err(_) => bail!("a frame reader panicked"),
            }
        }
        ensure!(!out.is_empty(), "no frames decoded from movie");
        Ok(out)
    })
}

pub fn export_audio(movie: &Path, wav: &Path) -> Result<()> {
    output(
        ffmpeg()
            .arg("-i")
            .arg(movie)
            .args(["-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "-y"])
            .arg(wav),
        Duration::from_secs(120),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_request_gets_the_frame_on_screen_at_that_moment() {
        // Red, green, blue and white frames start at 0, 250, 500 and 750 ms of a 1 s movie.
        let movie = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/media/rgbw.mp4");
        let times = [0, 249, 250, 500, 501, 749, 750, 800, 999];
        let decoded = frames(&movie, FrameTimes::At(&times), 0).unwrap();
        let colors: Vec<_> = decoded
            .iter()
            .map(|f| {
                let [r, g, b] = [0usize, 1, 2].map(|i| f.rgba[i] > 128);
                (f.t_ms, (r, g, b))
            })
            .collect();
        let (red, green, blue, white) = (
            (true, false, false),
            (false, true, false),
            (false, false, true),
            (true, true, true),
        );
        assert_eq!(
            colors,
            [
                (0, red),
                (249, red),
                (250, green),
                (500, blue),
                (501, blue),
                (749, blue),
                (750, white),
                (800, white),
                (999, white),
            ]
        );
    }
}
