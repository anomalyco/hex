//! Portable (Linux and Windows) delivery of finished Screenshots
//! recordings.
//!
//! The Linux and Windows capture backends write an H.264 movie without an
//! audio track (`recording.mp4`) and keep audio separately in the bundle's
//! WAV (`audio.wav`, 16 kHz mono PCM16, plus optional native-rate
//! `mic.wav`). Valid silent/empty WAVs (microphone off) are ignored so no
//! silent audio sidecar or track is delivered.
//!
//! Audio timing comes from the manifest: the movie starts
//! `video_offset_ms` after bundle clock zero, while the WAV starts at zero,
//! so the audio offset is `-video_offset_ms` (positive offsets delay audio).
//! Linux muxes video (stream copy) with AAC microphone audio through the
//! existing `ffmpeg` requirement via `desktop::background_process`; Windows
//! calls the sibling `windows_mux::mux`. If muxing is unavailable or fails,
//! delivery falls back to exporting the playable silent MP4 plus the
//! same-stem lossless `.wav` sidecar and reports `audio_mux_unavailable`.
//! Staging is removed only after the movie and its audio (embedded or
//! sidecar) are safely published, using the shared `capture_host::staging`
//! validation.
//!
//! Configured Save, Copy file, Show quick access and Open editor are honored
//! where the nonmac surfaces exist: Save and Copy file (Windows clipboard
//! file drop / Linux X11 or Wayland file URI via the existing platform
//! clipboard layer) are supported after a successful save; quick-access cards
//! and the video editor are macOS-only and are reported as capability notes.
//! Save off cannot produce a durable file to copy or show, so the original
//! staging bundle is preserved and reported instead of silently discarded.

#[cfg(target_os = "linux")]
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::app_settings::ScreenshotSettings;
use crate::history::captures::{CaptureDraft, CaptureKind, CaptureWord};
use scrawl_capture::model::{RgbaFrame, ScrawlBundle};

#[cfg(test)]
mod tests;
#[cfg(target_os = "windows")]
mod windows_mux;

pub(super) const NOTE_AUDIO_SIDECAR_ONLY: &str = "audio_sidecar_only";
pub(super) const NOTE_QUICK_ACCESS_UNAVAILABLE: &str = "quick_access_unavailable";
pub(super) const NOTE_OPEN_EDITOR_UNAVAILABLE: &str = "open_editor_unavailable";
pub(super) const NOTE_COPY_REQUIRES_SAVE: &str = "copy_requires_saved_file";
pub(super) const NOTE_AUDIO_MUX_UNAVAILABLE: &str = "audio_mux_unavailable";
#[cfg(target_os = "linux")]
const MUX_TIMEOUT: Duration = Duration::from_secs(600);

pub(super) const FAIL_BUNDLE_UNREADABLE: &str = "bundle_unreadable";
pub(super) const FAIL_MOVIE_MISSING: &str = "movie_missing";
pub(super) const FAIL_MOVIE_NOT_PLAYABLE: &str = "movie_not_playable";
pub(super) const FAIL_AUDIO_UNREADABLE: &str = "audio_unreadable";
pub(super) const FAIL_FOLDER_UNAVAILABLE: &str = "folder_unavailable";
pub(super) const FAIL_MOVIE_EXPORT_FAILED: &str = "movie_export_failed";
pub(super) const FAIL_AUDIO_EXPORT_FAILED: &str = "audio_export_failed";
pub(super) const FAIL_COPY_FAILED: &str = "copy_failed";
pub(super) const FAIL_SAVE_OFF_UNSUPPORTED: &str = "save_off_unsupported";
pub(super) const NOTE_STAGING_CLEANUP_FAILED: &str = "staging_cleanup_failed";

/// What portable delivery did with one finished recording. Failure and note
/// values are static codes safe to log and surface in a nonmac report UI.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct DeliveryReport {
    pub(super) movie: Option<PathBuf>,
    pub(super) audio: Option<PathBuf>,
    pub(super) saved: bool,
    pub(super) audio_embedded: bool,
    pub(super) copied: bool,
    pub(super) staging_removed: bool,
    pub(super) failures: Vec<&'static str>,
    pub(super) notes: Vec<&'static str>,
}

impl DeliveryReport {
    pub(super) fn failed(&self) -> bool {
        !self.failures.is_empty()
    }
}

/// The capture host's hook for each finished Screenshots recording on
/// Linux/Windows: delivery runs on its own thread so the capture finisher
/// stays responsive.
pub(super) fn written(bundle: PathBuf) {
    let live = super::staging::DeliveryLive::protect(bundle.clone());
    let spawned = std::thread::Builder::new()
        .name("hex-recording-portable".into())
        .spawn(move || {
            let report = {
                let _live = live;
                let settings = crate::app_settings::screenshot_settings();
                deliver(&bundle, &settings, SystemTime::now(), platform_copy_file)
            };
            for code in &report.failures {
                tracing::warn!(code = *code, "portable recording delivery failed");
            }
            for code in &report.notes {
                tracing::info!(code = *code, "portable recording delivery note");
            }
            if report.saved {
                tracing::info!(
                    audio_embedded = report.audio_embedded,
                    audio_sidecar = report.audio.is_some(),
                    copied = report.copied,
                    staging_removed = report.staging_removed,
                    "portable recording delivered"
                );
                #[cfg(not(test))]
                crate::app_settings::mark_capture_intro_seen();
            }
            super::staging::after_delivery(&bundle);
            if report.failed() {
                crate::feedback::play(crate::feedback::Tone::Error);
            }
        });
    if spawned.is_err() {
        tracing::warn!(
            code = "portable_recording_worker_failed",
            "could not start portable recording delivery"
        );
        super::staging::ensure_sweeper();
        crate::feedback::play(crate::feedback::Tone::Error);
    }
}

/// Copies an exported movie file to the platform clipboard.
#[cfg(target_os = "windows")]
fn platform_copy_file(path: &Path) -> bool {
    scrawl_capture::win::clipboard::set_file(path).is_ok()
}

#[cfg(target_os = "linux")]
fn platform_copy_file(path: &Path) -> bool {
    super::with_linux_paster(|paster| paster.copy_file_uri(path)).is_ok()
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn platform_copy_file(_path: &Path) -> bool {
    false
}

/// Muxes the audio WAV into the movie when the platform backend supports it.
fn platform_mux_audio(movie: &Path, wav: &Path, output: &Path, audio_offset_ms: i64) -> bool {
    #[cfg(target_os = "linux")]
    {
        linux_mux(movie, wav, output, audio_offset_ms).is_ok()
    }
    #[cfg(target_os = "windows")]
    {
        windows_mux::mux(movie, wav, output, audio_offset_ms).is_ok()
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = (movie, wav, output, audio_offset_ms);
        false
    }
}

#[cfg(target_os = "linux")]
fn linux_mux(movie: &Path, wav: &Path, output: &Path, audio_offset_ms: i64) -> Result<(), ()> {
    let mut command = crate::desktop::background_process::command("ffmpeg");
    command.args(linux_mux_args(movie, wav, output, audio_offset_ms));
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    wait_bounded(command, MUX_TIMEOUT)
}

#[cfg(target_os = "linux")]
fn linux_mux_args(movie: &Path, wav: &Path, output: &Path, audio_offset_ms: i64) -> Vec<OsString> {
    let mut filter = Vec::new();
    if audio_offset_ms < 0 {
        let trim_ms = audio_offset_ms.unsigned_abs();
        filter.push(format!(
            "atrim=start={}.{:03}",
            trim_ms / 1000,
            trim_ms % 1000
        ));
        filter.push("asetpts=PTS-STARTPTS".to_owned());
    } else if audio_offset_ms > 0 {
        filter.push(format!("adelay={audio_offset_ms}:all=1"));
    }
    filter.push("apad".to_owned());
    let filter = filter.join(",");
    [
        OsString::from("-hide_banner"),
        OsString::from("-nostats"),
        OsString::from("-loglevel"),
        OsString::from("error"),
        OsString::from("-i"),
        movie.as_os_str().to_owned(),
        OsString::from("-i"),
        wav.as_os_str().to_owned(),
        OsString::from("-map"),
        OsString::from("0:v:0"),
        OsString::from("-map"),
        OsString::from("1:a:0"),
        OsString::from("-c:v"),
        OsString::from("copy"),
        OsString::from("-c:a"),
        OsString::from("aac"),
        OsString::from("-b:a"),
        OsString::from("160k"),
        OsString::from("-af"),
        OsString::from(filter),
        OsString::from("-shortest"),
        OsString::from("-movflags"),
        OsString::from("+faststart"),
        OsString::from("-f"),
        OsString::from("mp4"),
        OsString::from("-y"),
        output.as_os_str().to_owned(),
    ]
    .to_vec()
}

#[cfg(target_os = "linux")]
fn stop_and_reap(child: &mut std::process::Child, pid: u32, reason: &'static str) {
    if child.kill().is_err() {
        tracing::warn!(
            code = "mux_kill_failed",
            pid,
            reason,
            "could not signal recording mux"
        );
    }
    if child.wait().is_err() {
        tracing::warn!(
            code = "mux_wait_failed",
            pid,
            reason,
            "could not reap recording mux"
        );
    }
}

#[cfg(target_os = "linux")]
fn wait_bounded(mut command: std::process::Command, timeout: Duration) -> Result<(), ()> {
    let mut child = command.spawn().map_err(|_| {
        tracing::warn!(code = "mux_spawn_failed", "could not start recording mux");
    })?;
    let pid = child.id();
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() >= deadline => {
                stop_and_reap(&mut child, pid, "timeout");
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => {
                stop_and_reap(&mut child, pid, "poll_failed");
                break None;
            }
        }
    };
    match status {
        Some(status) if status.success() => Ok(()),
        _ => Err(()),
    }
}

fn deliver(
    bundle: &Path,
    settings: &ScreenshotSettings,
    now: SystemTime,
    copy_file: impl FnOnce(&Path) -> bool,
) -> DeliveryReport {
    deliver_with_hooks(
        bundle,
        settings,
        now,
        platform_mux_audio,
        copy_file,
        crate::history::captures::record,
    )
}

fn deliver_with_hooks(
    bundle: &Path,
    settings: &ScreenshotSettings,
    now: SystemTime,
    mux_audio: impl FnOnce(&Path, &Path, &Path, i64) -> bool,
    copy_file: impl FnOnce(&Path) -> bool,
    record_capture: impl FnOnce(CaptureDraft),
) -> DeliveryReport {
    let mut report = DeliveryReport::default();
    if settings.record_quick_access {
        report.notes.push(NOTE_QUICK_ACCESS_UNAVAILABLE);
    }
    if settings.record_open_editor {
        report.notes.push(NOTE_OPEN_EDITOR_UNAVAILABLE);
    }
    if !settings.record_save_file {
        if settings.record_copy_file {
            report.notes.push(NOTE_COPY_REQUIRES_SAVE);
        }
        report.failures.push(FAIL_SAVE_OFF_UNSUPPORTED);
        return report;
    }

    let folder = settings.folder();
    if fs::create_dir_all(&folder).is_err() {
        report.failures.push(FAIL_FOLDER_UNAVAILABLE);
        return report;
    }
    let (directory, manifest) = match scrawl_capture::bundle::load_bundle_in(None, bundle) {
        Ok(loaded) => loaded,
        Err(_) => {
            report.failures.push(FAIL_BUNDLE_UNREADABLE);
            return report;
        }
    };
    let Some(movie_source) = manifest
        .video
        .as_deref()
        .and_then(|relative| safe_bundle_file(&directory, relative))
    else {
        report.failures.push(FAIL_MOVIE_MISSING);
        return report;
    };
    if !looks_like_mp4(&movie_source) {
        report.failures.push(FAIL_MOVIE_NOT_PLAYABLE);
        return report;
    }
    let audio_source = match select_audio(&directory, manifest.audio.as_deref()) {
        Ok(source) => source,
        Err(code) => {
            report.failures.push(code);
            return report;
        }
    };
    // Inspect manifest timing: the movie starts `video_offset_ms` after
    // bundle clock zero while audio.wav starts at zero (pre-roll included);
    // audio_stopped_at_ms is already reflected in the streamed WAV's length.
    let audio_offset_ms = audio_offset_from_manifest(manifest.video_offset_ms);
    let mut audio_embedded = false;
    let (movie_partial, audio_partial) = if let Some(audio) = audio_source.as_ref() {
        let mux_partial = match reserve_mux_partial(&folder) {
            Ok(path) => path,
            Err(_) => {
                report.failures.push(FAIL_MOVIE_EXPORT_FAILED);
                return report;
            }
        };
        let muxed = mux_audio(&movie_source, audio, &mux_partial, audio_offset_ms)
            && regular_file(&mux_partial)
            && looks_like_mp4(&mux_partial);
        if muxed {
            audio_embedded = true;
            (mux_partial, None)
        } else {
            let _ = fs::remove_file(&mux_partial);
            report.notes.push(NOTE_AUDIO_MUX_UNAVAILABLE);
            let movie_partial = match copy_to_partial(&movie_source, &folder, "movie") {
                Ok(path) => path,
                Err(_) => {
                    report.failures.push(FAIL_MOVIE_EXPORT_FAILED);
                    return report;
                }
            };
            let audio_partial = match copy_to_partial(audio, &folder, "audio") {
                Ok(path) => Some(path),
                Err(_) => {
                    let _ = fs::remove_file(&movie_partial);
                    report.failures.push(FAIL_AUDIO_EXPORT_FAILED);
                    return report;
                }
            };
            (movie_partial, audio_partial)
        }
    } else {
        let movie_partial = match copy_to_partial(&movie_source, &folder, "movie") {
            Ok(path) => path,
            Err(_) => {
                report.failures.push(FAIL_MOVIE_EXPORT_FAILED);
                return report;
            }
        };
        (movie_partial, None)
    };

    let stem = recording_stem(now);
    let mut published = None;
    for copy in 1..=10_000u32 {
        let candidate = if copy == 1 {
            stem.clone()
        } else {
            format!("{stem} ({copy})")
        };
        let movie_final = folder.join(format!("{candidate}.mp4"));
        let audio_final = audio_partial
            .as_ref()
            .map(|_| folder.join(format!("{candidate}.wav")));
        match publish_new(&movie_partial, &movie_final) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(_) => {
                report.failures.push(FAIL_MOVIE_EXPORT_FAILED);
                break;
            }
        }
        if let (Some(audio_partial), Some(audio_final)) = (&audio_partial, &audio_final) {
            match publish_new(audio_partial, audio_final) {
                Ok(true) => {}
                Ok(false) => {
                    let _ = fs::remove_file(&movie_final);
                    continue;
                }
                Err(_) => {
                    let _ = fs::remove_file(&movie_final);
                    report.failures.push(FAIL_AUDIO_EXPORT_FAILED);
                    break;
                }
            }
        }
        published = Some((movie_final, audio_final));
        break;
    }
    let _ = fs::remove_file(&movie_partial);
    if let Some(path) = &audio_partial {
        let _ = fs::remove_file(path);
    }
    let Some((movie_final, audio_final)) = published else {
        if report.failures.is_empty() {
            report.failures.push(FAIL_MOVIE_EXPORT_FAILED);
        }
        return report;
    };
    report.movie = Some(movie_final);
    report.audio = audio_final;
    report.saved = true;
    report.audio_embedded = audio_embedded;
    if report.audio.is_some() {
        report.notes.push(NOTE_AUDIO_SIDECAR_ONLY);
    }
    if let Some(movie) = report.movie.as_deref() {
        record_capture(build_history_draft(&manifest, &directory, movie));
    }

    if settings.record_copy_file {
        let copied = report.movie.as_deref().is_some_and(copy_file);
        if copied {
            report.copied = true;
        } else {
            report.failures.push(FAIL_COPY_FAILED);
        }
    }

    let audio_preserved = audio_source.is_none() || audio_embedded || report.audio.is_some();
    if report.saved && audio_preserved && super::staging::is_staging_bundle(bundle) {
        let exports_outside = report
            .movie
            .iter()
            .chain(report.audio.iter())
            .all(|export| !export.starts_with(bundle) && !bundle.starts_with(export));
        if exports_outside {
            match super::staging::remove_staging_bundle(bundle) {
                Ok(()) => report.staging_removed = true,
                Err(_) => {
                    report.notes.push(NOTE_STAGING_CLEANUP_FAILED);
                    tracing::warn!(
                        code = NOTE_STAGING_CLEANUP_FAILED,
                        "could not clean up portable recording staging"
                    );
                }
            }
        }
    }
    report
}

fn build_history_draft(manifest: &ScrawlBundle, directory: &Path, movie: &Path) -> CaptureDraft {
    let (width, height) = manifest.target.frame.logical_size();
    let timed: Vec<CaptureWord> = manifest
        .transcript
        .words
        .iter()
        .map(|word| CaptureWord {
            t0: word.t0.saturating_sub(manifest.video_offset_ms),
            t1: word.t1.saturating_sub(manifest.video_offset_ms),
            text: word.text.clone(),
        })
        .collect();
    let words = if manifest.transcript.text.trim().is_empty() {
        timed
            .iter()
            .map(|word| word.text.trim())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        manifest.transcript.text.trim().to_owned()
    };
    CaptureDraft {
        kind: CaptureKind::Recording,
        file: movie.to_path_buf(),
        size: [
            width.round().max(0.0) as u32,
            height.round().max(0.0) as u32,
        ],
        duration_ms: manifest.duration_ms,
        words,
        timed,
        thumbnail_png: make_thumbnail_png(directory, manifest),
    }
}

fn make_thumbnail_png(directory: &Path, manifest: &ScrawlBundle) -> Vec<u8> {
    let source = manifest
        .keyframes
        .iter()
        .find_map(|keyframe| safe_bundle_file(directory, &keyframe.file))
        .or_else(|| {
            if manifest.contact_sheet.is_empty() {
                None
            } else {
                safe_bundle_file(directory, &manifest.contact_sheet)
            }
        });
    let Some(source) = source else {
        return Vec::new();
    };
    let Ok(bytes) = fs::read(source) else {
        return Vec::new();
    };
    let Ok(png) = scrawl_capture::contact_sheet::as_png(&bytes) else {
        return Vec::new();
    };
    let Ok(frame) = scrawl_capture::render::decode_png(std::io::Cursor::new(&png)) else {
        return Vec::new();
    };
    if frame.width.max(frame.height) <= crate::history::captures::THUMB_PX {
        return png;
    }
    let small = scale_thumbnail(frame);
    scrawl_capture::render::encode_png(&small).unwrap_or_default()
}

/// Shrinks `frame` to fit within the history thumbnail edge, preserving its
/// aspect ratio.
fn scale_thumbnail(frame: RgbaFrame) -> RgbaFrame {
    let (sw, sh) = (frame.width, frame.height);
    let long = sw.max(sh);
    let thumb = crate::history::captures::THUMB_PX;
    if long <= thumb {
        return frame;
    }
    let scale = f64::from(thumb) / f64::from(long);
    let w = ((f64::from(sw) * scale).round() as u32).clamp(1, thumb);
    let h = ((f64::from(sh) * scale).round() as u32).clamp(1, thumb);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let sy = (u64::from(y) * u64::from(sh) / u64::from(h)) as u32;
        for x in 0..w {
            let sx = (u64::from(x) * u64::from(sw) / u64::from(w)) as u32;
            let at = ((sy * sw + sx) * 4) as usize;
            rgba.extend_from_slice(&frame.rgba[at..at + 4]);
        }
    }
    RgbaFrame::new(frame.t_ms, w, h, rgba)
}

/// Resolves a bundle-relative asset without following symlinks or escaping
/// the package directory.
fn safe_bundle_file(directory: &Path, relative: &str) -> Option<PathBuf> {
    if relative.is_empty() {
        return None;
    }
    let mut path = directory.to_path_buf();
    for part in relative.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains(['\\', ':']) {
            return None;
        }
        path.push(part);
    }
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() || meta.file_type().is_symlink() {
        return None;
    }
    Some(path)
}

fn regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file() && !meta.is_symlink())
}

fn looks_like_mp4(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut header = [0u8; 12];
    if file.read_exact(&mut header).is_err() {
        return false;
    }
    &header[4..8] == b"ftyp"
}

/// Reads a WAV's header and samples: `Ok(true)` when it has non-silent
/// audio, `Ok(false)` when it is a valid all-silent/empty WAV (microphone
/// off), and `Err(())` when it is not a regular readable PCM WAV.
fn wav_audio_state(path: &Path) -> Result<bool, ()> {
    if !regular_file(path) {
        return Err(());
    }
    let mut file = File::open(path).map_err(|_| ())?;
    let mut header = [0u8; 12];
    file.read_exact(&mut header).map_err(|_| ())?;
    if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return Err(());
    }
    let reader = hound::WavReader::open(path).map_err(|_| ())?;
    for sample in reader.into_samples::<i16>() {
        let sample = sample.map_err(|_| ())?;
        if sample.unsigned_abs() > 1 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The WAV starts at the capture clock's zero while the movie starts
/// `video_offset_ms` later; positive offsets delay audio.
fn audio_offset_from_manifest(video_offset_ms: u64) -> i64 {
    let video_offset = i64::try_from(video_offset_ms).unwrap_or(i64::MAX);
    0i64.saturating_sub(video_offset)
}

/// Picks the best bundle audio for muxing or a lossless WAV sidecar:
/// native-rate `mic.wav` beside the video first, then the manifest's audio
/// asset. Valid silent/empty WAVs (microphone off) produce no audio at all,
/// so delivery never exports or muxes a silent WAV.
fn select_audio(
    directory: &Path,
    manifest_audio: Option<&str>,
) -> Result<Option<PathBuf>, &'static str> {
    let mic = directory.join("mic.wav");
    let mut mic_silent = false;
    let mut mic_unreadable = false;
    match fs::symlink_metadata(&mic) {
        Ok(meta) if meta.file_type().is_file() && !meta.is_symlink() => match wav_audio_state(&mic)
        {
            Ok(true) => return Ok(Some(mic)),
            Ok(false) => mic_silent = true,
            Err(()) => mic_unreadable = true,
        },
        Ok(_) => mic_unreadable = true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => mic_unreadable = true,
    }
    if let Some(relative) = manifest_audio {
        let Some(path) = safe_bundle_file(directory, relative) else {
            return Err(FAIL_AUDIO_UNREADABLE);
        };
        return match wav_audio_state(&path) {
            Ok(true) => Ok(Some(path)),
            Ok(false) => Ok(None),
            Err(()) => Err(FAIL_AUDIO_UNREADABLE),
        };
    }
    if mic_unreadable {
        return Err(FAIL_AUDIO_UNREADABLE);
    }
    if mic_silent {
        return Ok(None);
    }
    Ok(None)
}

static NEXT_PARTIAL: AtomicU64 = AtomicU64::new(0);

fn copy_to_partial(source: &Path, folder: &Path, label: &str) -> io::Result<PathBuf> {
    if !regular_file(source) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "recording asset is not a regular file",
        ));
    }
    let (path, mut target) = loop {
        let n = NEXT_PARTIAL.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!(
            ".hex-recording-{}-{label}-{n}.partial",
            std::process::id()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => break (path, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let copied = (|| -> io::Result<()> {
        let mut source = File::open(source)?;
        io::copy(&mut source, &mut target)?;
        target.flush()?;
        Ok(())
    })();
    drop(target);
    if let Err(error) = copied {
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    Ok(path)
}

/// Reserves a unique hidden `.mp4` output path for the platform muxer.
fn reserve_mux_partial(folder: &Path) -> io::Result<PathBuf> {
    loop {
        let n = NEXT_PARTIAL.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!(".hex-recording-{}-mux-{n}.mp4", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => {
                drop(file);
                let _ = fs::remove_file(&path);
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

/// Publishes `partial` at `final` without replacing an existing path.
/// Hard-link first (atomic no-replace on Unix and NTFS); falls back to an
/// exclusive create + copy where hard links are unavailable.
fn publish_new(partial: &Path, final_path: &Path) -> io::Result<bool> {
    match fs::hard_link(partial, final_path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(_) => {
            let mut target = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(final_path)
            {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
                Err(error) => return Err(error),
            };
            let copied = (|| -> io::Result<()> {
                let mut source = File::open(partial)?;
                io::copy(&mut source, &mut target)?;
                target.flush()?;
                Ok(())
            })();
            if copied.is_err() {
                let _ = fs::remove_file(final_path);
            }
            copied.map(|()| true)
        }
    }
}

fn recording_stem(now: SystemTime) -> String {
    let seconds = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let days = (seconds / 86_400) as i64;
    let of_day = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    let (hour, minute, second) = (of_day / 3_600, (of_day % 3_600) / 60, of_day % 60);
    format!("Hex Recording {year:04}-{month:02}-{day:02} at {hour:02}.{minute:02}.{second:02} UTC")
}

/// Civil UTC date from days since 1970-01-01 (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}
