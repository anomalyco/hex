//! `scrawl-helper`, the Swift executable shipped beside `hex` (see `helper/main.swift`).
//!
//! It owns the Apple frameworks that are Swift-only or absent from the objc2 bindings Hex
//! uses: SpeechAnalyzer transcription, CoreMediaIO/AVFoundation iPhone capture with a live
//! mirror window, and AVFoundation movie decoding.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use crate::model::{RgbaFrame, TranscriptData, TranscriptSegment, WordTiming};

mod preview_audio;
pub use preview_audio::preview_audio;
pub(crate) mod hud_fx;

pub fn path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("HEX_HELPER").or_else(|| std::env::var_os("SCRAWL_HELPER"))
    {
        return Ok(PathBuf::from(path));
    }
    let raw_exe = std::env::current_exe().context("Could not locate Hex")?;
    let exe = std::fs::canonicalize(&raw_exe).unwrap_or(raw_exe);
    helper_dirs(&exe)
        .map(|dir| dir.join("scrawl-helper"))
        .find(|path| path.is_file())
        .context("scrawl-helper is missing; rebuild Hex")
}

/// Where a helper can sit: beside the executable, one level up from `target/*/deps` for tests,
/// and the profile directory for cargo 1.100's `build/<package>/<hash>/out` test binaries.
fn helper_dirs(exe: &Path) -> impl Iterator<Item = &Path> {
    let profile = exe
        .ancestors()
        .find(|path| path.ends_with("build"))
        .and_then(Path::parent);
    exe.ancestors().skip(1).take(2).chain(profile)
}

/// Runs a helper command to completion and parses its JSON output.
fn run<T: for<'de> Deserialize<'de>>(args: &[&std::ffi::OsStr], timeout: Duration) -> Result<T> {
    run_program(&path()?, args, timeout)
}

fn run_program<T: for<'de> Deserialize<'de>>(
    program: &Path,
    args: &[&std::ffi::OsStr],
    timeout: Duration,
) -> Result<T> {
    run_program_with_stop(program, args, timeout, None)
}

fn run_program_with_stop<T: for<'de> Deserialize<'de>>(
    program: &Path,
    args: &[&std::ffi::OsStr],
    timeout: Duration,
    stop: Option<&AtomicBool>,
) -> Result<T> {
    if stop.is_some_and(|stop| stop.load(Ordering::Relaxed)) {
        bail!("scrawl-helper {:?} stopped", args.first());
    }
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Could not start scrawl-helper")?;
    let mut stdout = child.stdout.take().context("No helper stdout")?;
    let mut stderr = child.stderr.take().context("No helper stderr")?;
    let caller = std::thread::current();
    let eof = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reader_eof = std::sync::Arc::clone(&eof);
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.read_to_end(&mut out);
        reader_eof.store(true, std::sync::atomic::Ordering::Release);
        caller.unpark();
        out
    });
    let err_reader = std::thread::spawn(move || {
        let mut message = String::new();
        let _ = stderr.read_to_string(&mut message);
        message
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        if stop.is_some_and(|stop| stop.load(Ordering::Relaxed)) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("scrawl-helper {:?} stopped", args.first());
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        let now = Instant::now();
        if now >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("scrawl-helper {:?} timed out", args.first());
        }
        let wait = if stop.is_some() {
            Duration::from_millis(20).min(deadline - now)
        } else if eof.load(std::sync::atomic::Ordering::Acquire) {
            Duration::from_millis(10).min(deadline - now)
        } else {
            deadline - now
        };
        std::thread::park_timeout(wait);
    };
    let out = reader.join().unwrap_or_default();
    let message = err_reader.join().unwrap_or_default();
    if !status.success() {
        bail!("{}", message.trim());
    }
    serde_json::from_slice(&out).context("Invalid scrawl-helper output")
}

fn os(s: &str) -> &std::ffi::OsStr {
    std::ffi::OsStr::new(s)
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct PhoneDevice {
    pub id: String,
    pub name: String,
    pub model: String,
    pub width: u32,
    pub height: u32,
}

/// What macOS has granted Hex, from a fresh helper process (a long-running one can miss a
/// Screen Recording grant).
pub fn permissions()
-> Result<std::collections::BTreeMap<crate::permissions::Permission, crate::permissions::Status>> {
    run(&[os("permissions")], Duration::from_secs(5))
}

/// Cabled iPhones and iPads, from the USB registry (no camera permission needed). `id` is the
/// USB serial and the size is unknown until the mirror attaches.
pub fn devices() -> Result<Vec<PhoneDevice>> {
    run(&[os("devices")], Duration::from_secs(5))
}

#[derive(Deserialize)]
struct Transcript {
    #[serde(default)]
    engine: Option<String>,
    locale: String,
    text: String,
    segments: Vec<TranscriptSegment>,
    words: Vec<WordTiming>,
    /// No usable speech model: `downloading`, `unsupported` or `failed` (with `error`); on macOS
    /// 15 also `permission` (Speech Recognition is off) or `dictation` (no Dictation model).
    #[serde(default)]
    missing: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

/// On-device transcription with measured word timings: SpeechAnalyzer on macOS 26,
/// SFSpeechRecognizer on macOS 15. Without a speech model the transcript is empty and `missing`
/// says why.
pub fn transcribe(audio: &Path) -> Result<TranscriptData> {
    let locale = crate::speech_model::locale_args();
    let mut args = vec![os("transcribe"), audio.as_os_str()];
    args.extend(locale.iter().map(|arg| arg.as_os_str()));
    let transcript: Transcript = run(&args, Duration::from_secs(180))?;
    let engine = transcript
        .engine
        .unwrap_or_else(|| "SpeechTranscriber".into());
    let missing = transcript.missing.map(|why| {
        crate::speech_model::missing(&why, &transcript.locale, transcript.error.as_deref())
    });
    Ok(TranscriptData {
        source: if missing.is_some() {
            "offline".into()
        } else if engine == "SFSpeechRecognizer" {
            "sf-speech-recognizer".into()
        } else {
            "speech-analyzer".into()
        },
        model: Some(format!("{engine} {}", transcript.locale)),
        text: transcript.text,
        segments: transcript.segments,
        words: transcript.words,
        estimated: false,
        missing,
    })
}

/// One line of `scrawl-helper speech-model [--install]`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct SpeechModelLine {
    pub status: String,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub locale: Option<String>,
    #[serde(default)]
    pub locales: Option<Vec<String>>,
    #[serde(default)]
    pub progress: Option<f64>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Runs `scrawl-helper speech-model --install` for the chosen language, handing each line to
/// `line` as it comes. The download can take minutes; the helper exits when it's done or has
/// failed, and is killed as soon as `stop` says a newer check superseded it.
pub fn install_speech_model(
    stop: &dyn Fn() -> bool,
    line: impl FnMut(SpeechModelLine),
) -> Result<()> {
    let mut command = Command::new(path()?);
    command.args(["speech-model", "--install"]);
    command.args(crate::speech_model::locale_args());
    install_with(command, stop, line)
}

fn install_with(
    mut command: Command,
    stop: &dyn Fn() -> bool,
    mut line: impl FnMut(SpeechModelLine),
) -> Result<()> {
    use std::io::BufRead;
    use std::sync::mpsc::RecvTimeoutError;

    if stop() {
        return Ok(());
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Could not start scrawl-helper")?;
    let stdout = child.stdout.take().context("No helper stdout")?;
    let mut stderr = child.stderr.take().context("No helper stderr")?;
    let errors = std::thread::spawn(move || {
        let mut message = String::new();
        let _ = stderr.read_to_string(&mut message);
        message
    });
    let (sender, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for text in std::io::BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
        {
            if sender.send(text).is_err() {
                break;
            }
        }
    });
    loop {
        if stop() {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }
        match lines.recv_timeout(Duration::from_millis(250)) {
            Ok(text) => {
                if let Ok(parsed) = serde_json::from_str(&text) {
                    line(parsed);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let exit_deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= exit_deadline || stop() {
            let _ = child.kill();
            break child.wait()?;
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let message = errors.join().unwrap_or_default();
    if !status.success() {
        bail!("{}", message.trim());
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    pub duration_ms: u64,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub audio_tracks: u32,
    /// The video track's nominal frame rate (0 when unknown).
    #[serde(default)]
    pub fps: f64,
    /// Where the video track ends on the movie's timeline.
    #[serde(default)]
    pub video_ms: u64,
}

pub fn probe(movie: &Path) -> Result<Probe> {
    run(&[os("probe"), movie.as_os_str()], Duration::from_secs(30))
}

/// How [`reencode`] writes a movie: a screen recording's own HEVC settings at `quality`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reencode {
    /// The longest side in pixels; a smaller movie keeps its own.
    pub max_edge: u32,
    /// HEVC's constant quality, from 0 to 1.
    pub quality: f64,
    /// At most this many frames a second.
    pub fps: u32,
    /// Only this span, in ms; `None` is the whole movie.
    pub span: Option<[u64; 2]>,
}

const REENCODE_TIMEOUT: Duration = Duration::from_secs(1800);

/// Re-encodes `movie` into `out` (an `.mp4`) as [`Reencode`] says, audio copied, handing
/// `progress` the share done (0 to 1) as it goes. Runs at utility priority.
pub fn reencode(
    movie: &Path,
    out: &Path,
    how: Reencode,
    mut progress: impl FnMut(f64),
) -> Result<crate::retention::Shrunk> {
    use std::io::BufRead;
    let numbers = [
        how.max_edge.to_string(),
        how.quality.clamp(0.0, 1.0).to_string(),
        how.fps.max(1).to_string(),
    ];
    let span = how
        .span
        .map(|[from, to]| [from.to_string(), to.to_string()]);
    let helper = path()?;
    let mut args = vec![
        os("-c"),
        os("utility"),
        helper.as_os_str(),
        os("shrink"),
        movie.as_os_str(),
        os("--out"),
        out.as_os_str(),
        os("--max-edge"),
        os(&numbers[0]),
        os("--quality"),
        os(&numbers[1]),
        os("--fps"),
        os(&numbers[2]),
        os("--progress"),
    ];
    if let Some([from, to]) = &span {
        args.extend([os("--from"), os(from), os("--to"), os(to)]);
    }
    let mut child = Command::new("/usr/sbin/taskpolicy")
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Could not start scrawl-helper")?;
    let stdout = child.stdout.take().context("No helper stdout")?;
    let mut stderr = child.stderr.take().context("No helper stderr")?;
    let errors = std::thread::spawn(move || {
        let mut message = String::new();
        let _ = stderr.read_to_string(&mut message);
        message
    });
    let (lines, read) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
        {
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + REENCODE_TIMEOUT;
    let mut last = None;
    loop {
        let line = match read.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(line) => line,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let _ = child.kill();
                let _ = child.wait();
                bail!("scrawl-helper shrink timed out");
            }
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        match value.get("progress").and_then(serde_json::Value::as_f64) {
            Some(share) => progress(share.clamp(0.0, 1.0)),
            None => last = Some(value),
        }
    }
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("scrawl-helper shrink timed out");
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let message = errors.join().unwrap_or_default();
    if !status.success() {
        bail!("{}", message.trim());
    }
    serde_json::from_value(last.context("scrawl-helper wrote no result")?)
        .context("Invalid scrawl-helper output")
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trimmed {
    pub duration_ms: u64,
}

/// Copies `movie` from `from_ms` to `to_ms` into `out` as an MPEG-4, without re-encoding.
pub fn trim(movie: &Path, out: &Path, from_ms: u64, to_ms: u64) -> Result<Trimmed> {
    let (from, to) = (from_ms.to_string(), to_ms.to_string());
    run(
        &[
            os("trim"),
            movie.as_os_str(),
            os("--out"),
            out.as_os_str(),
            os("--from"),
            os(&from),
            os("--to"),
            os(&to),
        ],
        Duration::from_secs(300),
    )
}

/// One audio file [`mux`] lays into a movie: its time zero sits `offset_ms` after the movie's
/// start, or before it when negative.
pub struct MuxAudio<'a> {
    pub file: &'a Path,
    pub offset_ms: i64,
}

/// What [`mux_with_info`] wrote: the audio track count, the output movie's duration and video
/// pixels, and the input audio tracks laid into the mix (0-based `--audio` indices).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MuxInfo {
    pub audio_tracks: usize,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub audible_inputs: Vec<usize>,
}

impl MuxInfo {
    /// The output movie's video size in pixels, when the helper reported both sides.
    pub fn pixels(&self) -> Option<[u32; 2]> {
        match (self.width, self.height) {
            (Some(width), Some(height)) if width > 0 && height > 0 => Some([width, height]),
            _ => None,
        }
    }
}

/// `movie`'s video copied into `out` (an `.mp4`) with `audio` mixed into one AAC track,
/// trimmed to the movie. When `skip_silent` is true, silent input tracks are skipped in memory
/// and [`MuxInfo::audible_inputs`] names the inputs that were laid in. Runs at normal priority
/// because the user waits for the recording card.
pub fn mux_with_info(
    movie: &Path,
    audio: &[MuxAudio<'_>],
    out: &Path,
    skip_silent: bool,
) -> Result<MuxInfo> {
    let offsets: Vec<String> = audio.iter().map(|a| a.offset_ms.to_string()).collect();
    let mut args = vec![os("mux"), movie.as_os_str(), os("--out"), out.as_os_str()];
    if skip_silent {
        args.push(os("--skip-silent"));
    }
    for (input, offset) in audio.iter().zip(&offsets) {
        args.extend([
            os("--audio"),
            input.file.as_os_str(),
            os("--offset"),
            os(offset),
        ]);
    }
    run(&args, Duration::from_secs(600))
}

/// `movie`'s video copied into `out` (an `.mp4`) with `audio` mixed into one AAC track,
/// trimmed to the movie. Runs at normal priority because the user waits for the recording card.
pub fn mux(movie: &Path, audio: &[MuxAudio<'_>], out: &Path) -> Result<()> {
    mux_with_info(movie, audio, out, false).map(|_| ())
}

/// One audio file [`remix`] lays into a movie: its time zero sits `offset_ms` after the movie's
/// start (before it when negative), mixed at the explicit linear `gain` (0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixInput<'a> {
    pub file: &'a Path,
    pub offset_ms: i64,
    pub gain: f32,
}

/// Copies `movie`'s video into a new `out` (an `.mp4`) with `audio` mixed into one AAC track on
/// the movie's clock. Each input uses its explicit `gain`; an empty `audio` produces a silent
/// movie; `movie` itself may be an input when its soundtrack should be kept. The original
/// soundtrack is not copied unless included in `audio`. Refuses to replace an existing `out`.
/// Runs at normal priority; the output keeps the movie's duration and is intended to be trimmed
/// or re-encoded afterwards.
pub fn remix(movie: &Path, audio: &[MixInput<'_>], out: &Path) -> Result<()> {
    validate_remix(movie, audio, out)?;
    let offsets: Vec<String> = audio
        .iter()
        .map(|input| input.offset_ms.to_string())
        .collect();
    let gains: Vec<String> = audio
        .iter()
        .map(|input| input.gain.abs().to_string())
        .collect();
    let mut args = vec![os("remix"), movie.as_os_str(), os("--out"), out.as_os_str()];
    for (index, input) in audio.iter().enumerate() {
        args.extend([
            os("--audio"),
            input.file.as_os_str(),
            os("--offset"),
            os(&offsets[index]),
            os("--gain"),
            os(&gains[index]),
        ]);
    }
    let _: serde_json::Value = run(&args, Duration::from_secs(600))?;
    Ok(())
}

fn validate_remix(movie: &Path, audio: &[MixInput<'_>], out: &Path) -> Result<()> {
    ensure!(movie.is_file(), "the movie is not a file");
    ensure!(
        std::fs::symlink_metadata(out).is_err(),
        "the output already exists"
    );
    ensure!(
        !paths_alias(out, movie),
        "the output cannot replace the movie"
    );
    for input in audio {
        ensure!(
            input.gain.is_finite() && (0.0..=1.0).contains(&input.gain),
            "the audio gain must be finite and between 0 and 1"
        );
        ensure!(
            input.offset_ms != i64::MIN,
            "the audio offset is out of range"
        );
        ensure!(input.file.is_file(), "the audio file is not available");
        ensure!(
            !paths_alias(out, input.file),
            "the output cannot replace an audio source"
        );
    }
    Ok(())
}

fn paths_alias(a: &Path, b: &Path) -> bool {
    let resolve = |path: &Path| -> Option<PathBuf> {
        if let Ok(path) = std::fs::canonicalize(path) {
            return Some(path);
        }
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let name = path.file_name()?;
        Some(std::fs::canonicalize(parent).ok()?.join(name))
    };
    match (resolve(a), resolve(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Mixes a movie's audio to 16 kHz mono WAV, aligned to the movie's start.
pub fn export_audio(movie: &Path, wav: &Path) -> Result<()> {
    let _: serde_json::Value = run(
        &[os("audio"), movie.as_os_str(), wav.as_os_str()],
        Duration::from_secs(120),
    )?;
    Ok(())
}

#[derive(Deserialize)]
struct FrameFile {
    t: u64,
    actual: u64,
    width: u32,
    height: u32,
    file: PathBuf,
}

pub enum FrameTimes<'a> {
    /// Nearest decodable frame every N ms, stamped with its actual time.
    Every(u64),
    /// Exactly these times.
    At(&'a [u64]),
}

/// Decodes movie frames into memory; `max_edge` 0 keeps native size.
pub fn frames(movie: &Path, times: FrameTimes, max_edge: u32) -> Result<Vec<RgbaFrame>> {
    let dir = std::env::temp_dir().join(format!(
        "scrawl-frames-{}",
        crate::pipeline::make_bundle_id()
    ));
    let (flag, value, sampled) = match times {
        FrameTimes::Every(ms) => ("--every", ms.max(1).to_string(), true),
        FrameTimes::At(times) => {
            if times.is_empty() {
                return Ok(Vec::new());
            }
            let list = times.iter().map(u64::to_string).collect::<Vec<_>>();
            ("--at", list.join(","), false)
        }
    };
    let edge = max_edge.to_string();
    let result: Result<Vec<FrameFile>> = run(
        &[
            os("frames"),
            movie.as_os_str(),
            os("--out-dir"),
            dir.as_os_str(),
            os(flag),
            os(&value),
            os("--max-edge"),
            os(&edge),
        ],
        Duration::from_secs(300),
    );
    let frames = result.and_then(|files| {
        if files.len() <= 1 {
            files
                .into_iter()
                .map(|file| {
                    let rgba = std::fs::read(&file.file)?;
                    ensure!(
                        rgba.len() == file.width as usize * file.height as usize * 4,
                        "Truncated helper frame"
                    );
                    let t = if sampled { file.actual } else { file.t };
                    Ok(RgbaFrame::new(t, file.width, file.height, rgba))
                })
                .collect()
        } else {
            let chunk_size = files.len().div_ceil(6).max(1);
            std::thread::scope(|scope| -> Result<Vec<RgbaFrame>> {
                let workers: Vec<_> = files
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || -> Result<Vec<RgbaFrame>> {
                            chunk
                                .iter()
                                .map(|file| {
                                    let rgba = std::fs::read(&file.file)?;
                                    ensure!(
                                        rgba.len()
                                            == file.width as usize * file.height as usize * 4,
                                        "Truncated helper frame"
                                    );
                                    let t = if sampled { file.actual } else { file.t };
                                    Ok(RgbaFrame::new(t, file.width, file.height, rgba))
                                })
                                .collect()
                        })
                    })
                    .collect();
                let mut out = Vec::with_capacity(files.len());
                for worker in workers {
                    out.extend(
                        worker
                            .join()
                            .map_err(|_| anyhow::anyhow!("Frame read worker panicked"))??,
                    );
                }
                Ok(out)
            })
        }
    });
    std::thread::spawn(move || {
        let _ = std::fs::remove_dir_all(dir);
    });
    frames
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_superseded_install_stops_without_waiting_for_the_helper() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            r#"echo '{"status":"downloading","progress":0.1}'; sleep 60"#,
        ]);
        let stop = AtomicBool::new(false);
        let started = Instant::now();
        let mut lines = Vec::new();
        install_with(command, &|| stop.load(Ordering::Relaxed), |l| {
            lines.push(l);
            stop.store(true, Ordering::Relaxed);
        })
        .unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(lines[0].status, "downloading");
    }

    #[test]
    fn run_program_drains_large_stderr_and_enforces_deadline_after_stdout_closes() {
        let dir = std::env::temp_dir().join(format!("hex-helper-err-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let script = dir.join("loud.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\nhead -c 131072 /dev/zero | tr '\\0' 'w' >&2\necho '{\"ok\":true}'\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let val: serde_json::Value = run_program(&script, &[], Duration::from_secs(5)).unwrap();
        assert_eq!(val["ok"], true);

        let hang = dir.join("hang.sh");
        std::fs::write(
            &hang,
            "#!/bin/sh\necho '{\"ok\":true}'\nexec >/dev/null\nsleep 30\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hang, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let started = Instant::now();
        let res: Result<serde_json::Value> = run_program(&hang, &[], Duration::from_millis(200));
        assert!(res.is_err());
        assert!(started.elapsed() < Duration::from_secs(3));
        let _ = std::fs::remove_dir_all(&dir);
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "scrawl-{tag}-{}-{}",
                std::process::id(),
                crate::pipeline::make_bundle_id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn join(&self, name: impl AsRef<Path>) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write_tone(path: &Path, seconds: f32) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        let samples = (48_000.0 * seconds) as u32;
        for i in 0..samples {
            let phase = i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0;
            writer.write_sample((phase.sin() * 8_000.0) as i16).unwrap();
        }
        writer.finalize().unwrap();
    }

    fn sample_peak(path: &Path) -> i64 {
        let mut reader = hound::WavReader::open(path).unwrap();
        reader
            .samples::<i16>()
            .map(|sample| i64::from(sample.unwrap().unsigned_abs()))
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn remix_guards_invalid_input_before_running_the_helper() {
        let dir = TempDir::new("remix-invalid");
        let movie = dir.join("movie.mp4");
        let audio = dir.join("audio.wav");
        let out = dir.join("out.mp4");
        std::fs::write(&movie, b"movie").unwrap();
        std::fs::write(&audio, b"audio").unwrap();

        let missing = dir.join("missing.wav");
        let missing_movie = dir.join("missing.mp4");
        for (result, needle) in [
            (remix(&missing_movie, &[], &out), "missing.mp4"),
            (
                remix(
                    &movie,
                    &[MixInput {
                        file: &missing,
                        offset_ms: 0,
                        gain: 1.0,
                    }],
                    &out,
                ),
                "missing.wav",
            ),
        ] {
            let error = result.unwrap_err().to_string();
            assert!(!error.contains(needle), "{error}");
            assert!(!error.contains(&dir.0.display().to_string()), "{error}");
            assert!(!out.exists());
        }

        for gain in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.01, 1.01] {
            let input = [MixInput {
                file: &audio,
                offset_ms: 0,
                gain,
            }];
            let error = remix(&movie, &input, &out).unwrap_err().to_string();
            assert!(!error.contains(&dir.0.display().to_string()), "{error}");
            assert!(!out.exists(), "{gain}");
        }
        let min_offset = [MixInput {
            file: &audio,
            offset_ms: i64::MIN,
            gain: 1.0,
        }];
        assert!(remix(&movie, &min_offset, &out).is_err());
        assert!(!out.exists());

        // Never replace or remove an existing destination, including a broken symlink.
        std::fs::write(&out, b"keep").unwrap();
        let error = remix(&movie, &[], &out).unwrap_err().to_string();
        assert!(!error.contains("out.mp4"), "{error}");
        assert!(!error.contains(&dir.0.display().to_string()), "{error}");
        assert_eq!(std::fs::read(&out).unwrap(), b"keep");

        let existing_dir = dir.join("existing-dir");
        std::fs::create_dir(&existing_dir).unwrap();
        let inside = existing_dir.join("keep.txt");
        std::fs::write(&inside, b"inside").unwrap();
        assert!(remix(&movie, &[], &existing_dir).is_err());
        assert!(existing_dir.is_dir());
        assert_eq!(std::fs::read(&inside).unwrap(), b"inside");

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let valid_target = dir.join("valid-target.txt");
            let valid_alias = dir.join("valid-alias.mp4");
            std::fs::write(&valid_target, b"target").unwrap();
            symlink(&valid_target, &valid_alias).unwrap();
            assert!(remix(&movie, &[], &valid_alias).is_err());
            assert_eq!(std::fs::read(&valid_target).unwrap(), b"target");
            assert_eq!(std::fs::read_link(&valid_alias).unwrap(), valid_target);

            let missing_target = dir.join("missing-target");
            let broken = dir.join("broken.mp4");
            symlink(&missing_target, &broken).unwrap();
            let error = remix(&movie, &[], &broken).unwrap_err().to_string();
            assert!(!error.contains("broken.mp4"), "{error}");
            assert!(!error.contains(&dir.0.display().to_string()), "{error}");
            assert!(std::fs::symlink_metadata(&broken).is_ok());
            assert_eq!(std::fs::read_link(&broken).unwrap(), missing_target);
            assert!(!missing_target.exists());
        }

        // Source aliases remain untouched; the output may not be any input.
        assert!(remix(&movie, &[], &movie).is_err());
        assert_eq!(std::fs::read(&movie).unwrap(), b"movie");
        let valid = [MixInput {
            file: &audio,
            offset_ms: 0,
            gain: 1.0,
        }];
        assert!(remix(&movie, &valid, &audio).is_err());
        assert_eq!(std::fs::read(&audio).unwrap(), b"audio");
    }

    fn write_silence(path: &Path, seconds: f32) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for _ in 0..(48_000.0 * seconds) as u32 {
            writer.write_sample(0_i16).unwrap();
        }
        writer.finalize().unwrap();
    }

    fn write_tone_peak(path: &Path, seconds: f32, peak: i16) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        let samples = (48_000.0 * seconds) as u32;
        for i in 0..samples {
            let phase = i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0;
            writer
                .write_sample((phase.sin() * f32::from(peak)) as i16)
                .unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn mux_info_parses_full_and_minimal_helper_results() {
        let full: MuxInfo = serde_json::from_str(
            r#"{"path":"out.mp4","audioTracks":2,"durationMs":2500,"width":1280,"height":720,"audibleInputs":[0,2]}"#,
        )
        .unwrap();
        assert_eq!(
            full,
            MuxInfo {
                audio_tracks: 2,
                duration_ms: Some(2_500),
                width: Some(1_280),
                height: Some(720),
                audible_inputs: vec![0, 2],
            }
        );
        assert_eq!(full.pixels(), Some([1_280, 720]));

        let minimal: MuxInfo = serde_json::from_str(r#"{"audioTracks":0}"#).unwrap();
        assert_eq!(minimal.audio_tracks, 0);
        assert_eq!(minimal.duration_ms, None);
        assert_eq!(minimal.width, None);
        assert_eq!(minimal.height, None);
        assert!(minimal.audible_inputs.is_empty());
        assert_eq!(minimal.pixels(), None);

        let zero = MuxInfo {
            audio_tracks: 0,
            duration_ms: Some(0),
            width: Some(0),
            height: Some(720),
            audible_inputs: Vec::new(),
        };
        assert_eq!(zero.pixels(), None);
    }

    #[test]
    fn mux_with_info_reports_output_metadata_and_skips_silent_inputs() {
        if path().is_err() {
            eprintln!("skipped: needs scrawl-helper");
            return;
        }
        let dir = TempDir::new("mux-info");
        let movie = dir.join("movie.mp4");
        let tone = dir.join("tone.m4a");
        let silent = dir.join("silent.wav");
        std::fs::write(
            &movie,
            include_bytes!("../../../tests/fixtures/media/rgbw.mp4"),
        )
        .unwrap();
        std::fs::write(
            &tone,
            include_bytes!("../../../tests/fixtures/media/sine-aac.m4a"),
        )
        .unwrap();
        write_silence(&silent, 0.5);
        let expected = probe(&movie).unwrap();
        let inputs = [
            MuxAudio {
                file: &silent,
                offset_ms: 0,
            },
            MuxAudio {
                file: &tone,
                offset_ms: 0,
            },
        ];
        let out = dir.join("kept.mp4");
        let info = mux_with_info(&movie, &inputs, &out, true).unwrap();
        assert_eq!(info.audio_tracks, 1);
        assert_eq!(info.audible_inputs, vec![1]);
        assert_eq!(
            info.pixels(),
            Some([expected.width, expected.height]),
            "{info:?} vs {expected:?}"
        );
        assert!(
            info.duration_ms.unwrap().abs_diff(expected.duration_ms) <= 50,
            "{info:?} vs {expected:?}"
        );

        let all_silent_out = dir.join("silent.mp4");
        let info = mux_with_info(&movie, &inputs[..1], &all_silent_out, true).unwrap();
        assert_eq!(info.audio_tracks, 0);
        assert!(info.audible_inputs.is_empty());
        assert_eq!(info.pixels(), Some([expected.width, expected.height]));
        assert_eq!(probe(&all_silent_out).unwrap().audio_tracks, 0);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [&out, &all_silent_out] {
                let mode = std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o600, "{} should stay owner-only", path.display());
            }
        }
    }

    #[test]
    fn mux_with_info_keeps_quiet_audio_near_minus_75_dbfs_and_drops_exact_silence() {
        if path().is_err() {
            eprintln!("skipped: needs scrawl-helper");
            return;
        }
        let dir = TempDir::new("mux-quiet");
        let movie = dir.join("movie.mp4");
        let quiet = dir.join("quiet.wav");
        let silent = dir.join("silent.wav");
        std::fs::write(
            &movie,
            include_bytes!("../../../tests/fixtures/media/rgbw.mp4"),
        )
        .unwrap();
        // 6/32768 is about -75 dBFS: above the 5/32768 floor, below the old 0.0005 one.
        write_tone_peak(&quiet, 0.5, 6);
        write_silence(&silent, 0.5);
        let inputs = [
            MuxAudio {
                file: &quiet,
                offset_ms: 0,
            },
            MuxAudio {
                file: &silent,
                offset_ms: 0,
            },
        ];
        let out = dir.join("quiet-kept.mp4");
        let info = mux_with_info(&movie, &inputs, &out, true).unwrap();
        assert_eq!(info.audio_tracks, 1, "quiet audible audio must be kept");
        assert_eq!(info.audible_inputs, vec![0]);
        assert_eq!(probe(&out).unwrap().audio_tracks, 1);

        let silent_out = dir.join("silence-dropped.mp4");
        let info = mux_with_info(&movie, &inputs[1..], &silent_out, true).unwrap();
        assert_eq!(info.audio_tracks, 0, "exact silence is still dropped");
        assert!(info.audible_inputs.is_empty());
    }

    #[test]
    fn remix_fixtures_cover_silence_self_mix_offsets_gains_and_duration() {
        if path().is_err() {
            eprintln!("skipped: needs scrawl-helper");
            return;
        }
        let dir = TempDir::new("remix-fixtures");
        let movie = dir.join("movie.mp4");
        let video_only = dir.join("video-only.mp4");
        let tone = dir.join("tone.m4a");
        std::fs::write(
            &movie,
            include_bytes!("../../../tests/fixtures/media/sine-video.mp4"),
        )
        .unwrap();
        std::fs::write(
            &video_only,
            include_bytes!("../../../tests/fixtures/media/rgbw.mp4"),
        )
        .unwrap();
        std::fs::write(
            &tone,
            include_bytes!("../../../tests/fixtures/media/sine-aac.m4a"),
        )
        .unwrap();
        let original = probe(&movie).unwrap();
        assert_eq!(original.audio_tracks, 1);

        let silent = dir.join("silent.mp4");
        remix(&movie, &[], &silent).unwrap();
        let probed = probe(&silent).unwrap();
        assert_eq!(probed.audio_tracks, 0, "empty audio is a silent movie");
        assert!(
            probed.duration_ms.abs_diff(original.duration_ms) <= 50,
            "{probed:?} vs {original:?}"
        );
        assert_eq!(
            [probed.width, probed.height],
            [original.width, original.height]
        );
        assert!(export_audio(&silent, &dir.join("silent.wav")).is_err());

        let original_wav = dir.join("original.wav");
        export_audio(&movie, &original_wav).unwrap();
        let original_peak = sample_peak(&original_wav);
        assert!(original_peak > 0);

        let self_mix = dir.join("self.mp4");
        remix(
            &movie,
            &[MixInput {
                file: &movie,
                offset_ms: 0,
                gain: 1.0,
            }],
            &self_mix,
        )
        .unwrap();
        let probed = probe(&self_mix).unwrap();
        assert_eq!(probed.audio_tracks, 1, "movie soundtrack added once");
        assert!(probed.duration_ms.abs_diff(original.duration_ms) <= 50);
        let self_wav = dir.join("self.wav");
        export_audio(&self_mix, &self_wav).unwrap();
        let self_peak = sample_peak(&self_wav);
        assert!(
            self_peak > original_peak / 2 && self_peak < original_peak * 2,
            "original soundtrack must not be duplicated: {self_peak} vs {original_peak}"
        );

        let quiet = dir.join("quiet.mp4");
        remix(
            &movie,
            &[MixInput {
                file: &movie,
                offset_ms: 0,
                gain: 0.25,
            }],
            &quiet,
        )
        .unwrap();
        let quiet_wav = dir.join("quiet.wav");
        export_audio(&quiet, &quiet_wav).unwrap();
        let quiet_peak = sample_peak(&quiet_wav);
        assert!(
            quiet_peak * 2 < self_peak && quiet_peak > 0,
            "explicit gain applied to a single input: {quiet_peak} vs {self_peak}"
        );

        let long_audio = dir.join("long.wav");
        write_tone(&long_audio, 1.5);
        let video_probe = probe(&video_only).unwrap();
        for (offset_ms, expect_audio) in [
            (0_i64, true),
            (250, true),
            (-250, true),
            (5_000, false),
            (-5_000, false),
        ] {
            let out = dir.join(format!("offset-{offset_ms}.mp4"));
            remix(
                &video_only,
                &[MixInput {
                    file: &long_audio,
                    offset_ms,
                    gain: 0.5,
                }],
                &out,
            )
            .unwrap();
            let probed = probe(&out).unwrap();
            assert_eq!(
                probed.audio_tracks == 1,
                expect_audio,
                "offset {offset_ms}: {probed:?}"
            );
            assert!(
                probed.duration_ms.abs_diff(video_probe.duration_ms) <= 50,
                "offset {offset_ms} changed duration: {probed:?} vs {video_probe:?}"
            );
        }

        let legacy = dir.join("legacy.mp4");
        mux(
            &video_only,
            &[
                MuxAudio {
                    file: &tone,
                    offset_ms: 0,
                },
                MuxAudio {
                    file: &tone,
                    offset_ms: 0,
                },
            ],
            &legacy,
        )
        .unwrap();
        let probed = probe(&legacy).unwrap();
        assert_eq!(probed.audio_tracks, 1);
        assert!(probed.duration_ms.abs_diff(video_probe.duration_ms) <= 50);
    }

    fn process_dead(pid: i32) -> bool {
        Command::new("/bin/kill")
            .arg("-0")
            .arg(pid.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_or(true, |status| !status.success())
    }

    #[test]
    fn a_stopped_or_timed_out_helper_is_killed_and_reaped() {
        for stopping in [true, false] {
            let dir = TempDir::new(if stopping {
                "helper-stop"
            } else {
                "helper-timeout"
            });
            let pid_file = dir.join("pid");
            let script = format!("echo $$ > '{}'; exec sleep 5", pid_file.display());
            let args = [os("-c"), os(&script)];
            let stop = AtomicBool::new(false);
            let timeout = if stopping {
                Duration::from_secs(5)
            } else {
                Duration::from_millis(1_000)
            };
            let started = Instant::now();
            let result = if stopping {
                std::thread::scope(|scope| {
                    scope.spawn(|| {
                        for _ in 0..200 {
                            if pid_file.exists() {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        std::thread::sleep(Duration::from_millis(30));
                        stop.store(true, Ordering::Relaxed);
                    });
                    run_program_with_stop::<serde_json::Value>(
                        Path::new("/bin/sh"),
                        &args,
                        timeout,
                        Some(&stop),
                    )
                })
            } else {
                run_program_with_stop::<serde_json::Value>(
                    Path::new("/bin/sh"),
                    &args,
                    timeout,
                    None,
                )
            };
            let elapsed = started.elapsed();
            assert!(result.is_err(), "{stopping}");
            assert!(elapsed < Duration::from_secs(3), "{stopping}: {elapsed:?}");
            let pid: i32 = std::fs::read_to_string(&pid_file)
                .unwrap()
                .trim()
                .parse()
                .unwrap();
            assert!(process_dead(pid), "helper pid {pid} survived ({stopping})");
        }
    }

    #[test]
    fn preview_audio_guards_and_writes_48k_stereo_pcm_without_partial_output() {
        if path().is_err() {
            eprintln!("skipped: needs scrawl-helper");
            return;
        }
        let dir = TempDir::new("preview-audio");
        let movie = dir.join("movie.mp4");
        std::fs::write(
            &movie,
            include_bytes!("../../../tests/fixtures/media/sine-video.mp4"),
        )
        .unwrap();
        let wav = dir.join("preview.wav");
        let stop = AtomicBool::new(false);
        preview_audio(&movie, &wav, &stop).unwrap();
        let mut reader = hound::WavReader::open(&wav).unwrap();
        let spec = reader.spec();
        assert_eq!(
            (spec.channels, spec.sample_rate, spec.bits_per_sample),
            (2, 48_000, 16)
        );
        let samples: Vec<i16> = reader
            .samples::<i16>()
            .map(|sample| sample.unwrap())
            .collect();
        assert!(samples.len() > 40_000, "{}", samples.len());
        assert!(samples.iter().any(|sample| (*sample).unsigned_abs() > 100));
        assert!(
            std::fs::read_dir(&dir.0)
                .unwrap()
                .filter_map(Result::ok)
                .all(|entry| !entry.file_name().to_string_lossy().contains(".preview-"))
        );

        let legacy = dir.join("legacy.wav");
        export_audio(&movie, &legacy).unwrap();
        let legacy_reader = hound::WavReader::open(&legacy).unwrap();
        let legacy_spec = legacy_reader.spec();
        assert_eq!((legacy_spec.channels, legacy_spec.sample_rate), (1, 16_000));

        let existing = dir.join("existing.wav");
        std::fs::write(&existing, b"keep").unwrap();
        let error = preview_audio(&movie, &existing, &stop)
            .unwrap_err()
            .to_string();
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
        assert!(!error.contains("existing.wav"), "{error}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let target = dir.join("missing-target");
            let broken = dir.join("broken.wav");
            symlink(&target, &broken).unwrap();
            assert!(preview_audio(&movie, &broken, &stop).is_err());
            assert!(std::fs::symlink_metadata(&broken).is_ok());
            assert_eq!(std::fs::read_link(&broken).unwrap(), target);
            assert!(!target.exists());
        }

        let stopped = dir.join("stopped.wav");
        let stop = AtomicBool::new(true);
        assert!(preview_audio(&movie, &stopped, &stop).is_err());
        assert!(!stopped.exists());
        assert!(
            std::fs::read_dir(&dir.0)
                .unwrap()
                .filter_map(Result::ok)
                .all(|entry| !entry.file_name().to_string_lossy().contains(".preview-"))
        );

        let no_audio = dir.join("video-only.mp4");
        std::fs::write(
            &no_audio,
            include_bytes!("../../../tests/fixtures/media/rgbw.mp4"),
        )
        .unwrap();
        let silent = dir.join("silent.wav");
        let never = AtomicBool::new(false);
        assert!(preview_audio(&no_audio, &silent, &never).is_err());
        assert!(!silent.exists());
    }

    #[test]
    fn a_span_after_the_last_change_keeps_a_whole_video_track() {
        let has_ffmpeg = Command::new("ffmpeg")
            .arg("-version")
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !has_ffmpeg || path().is_err() {
            eprintln!("skipped: needs ffmpeg and scrawl-helper");
            return;
        }
        let dir = std::env::temp_dir().join(format!("scrawl-vfr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let movie = dir.join("vfr.mov");
        let made = Command::new("ffmpeg")
            .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc=size=320x180:rate=1:duration=4")
            .args([
                "-vf",
                "setpts='if(eq(N,3),10/TB,N/TB)'",
                "-fps_mode",
                "passthrough",
            ])
            .args([
                "-c:v",
                "libx265",
                "-tag:v",
                "hvc1",
                "-x265-params",
                "log-level=error",
            ])
            .arg(&movie)
            .status()
            .unwrap();
        assert!(made.success());
        for (span, ms) in [([5_000, 8_000], 3_000), ([1_500, 6_000], 4_500)] {
            let out = dir.join(format!("out-{}.mp4", span[0]));
            let how = Reencode {
                max_edge: 320,
                quality: 0.5,
                fps: 30,
                span: Some(span),
            };
            reencode(&movie, &out, how, |_| {}).unwrap();
            let probed = probe(&out).unwrap();
            assert_eq!(probed.duration_ms, ms, "{span:?}");
            assert!(probed.video_ms.abs_diff(ms) <= 20, "{span:?}: {probed:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
