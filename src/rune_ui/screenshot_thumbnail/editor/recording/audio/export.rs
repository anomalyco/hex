//! Resolves a source to a readable WAV. WAV files are read directly with hound; other containers
//! (system AAC `.m4a`, a mixed movie file, etc.) go through the cancellable
//! `scrawl_capture::helper::preview_audio` 48 kHz stereo decode into a private temporary folder
//! owned by the workers and removed when the last worker releases it.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub(super) enum Resolved {
    Direct(PathBuf),
    Temp(Arc<TempFile>),
}

impl Resolved {
    pub(super) fn path(&self) -> &Path {
        match self {
            Self::Direct(path) => path,
            Self::Temp(temp) => temp.file(),
        }
    }
}

/// Why resolving a source did not produce a WAV. Cancellation is kept separate from failures so
/// stopping the editor never records a playback error.
pub(super) enum ResolveError {
    Stopped,
    Failed(String),
}

/// A private temporary folder holding an exported WAV. Dropping the last `Arc` removes both.
pub(super) struct TempFile {
    dir: PathBuf,
    file: PathBuf,
}

impl TempFile {
    pub(super) fn create() -> Result<Self, String> {
        let base = std::env::temp_dir();
        for _ in 0..16 {
            let nonce = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let dir = base.join(format!(
                "hex-recording-audio-{}-{nanos}-{nonce}",
                std::process::id()
            ));
            match create_private_dir(&dir) {
                Ok(true) => {
                    let file = dir.join("audio.wav");
                    return Ok(Self { dir, file });
                }
                Ok(false) => continue,
                Err(error) => {
                    return Err(format!("could not create audio temporary folder: {error}"));
                }
            }
        }
        Err("could not create audio temporary folder".into())
    }

    pub(super) fn file(&self) -> &Path {
        &self.file
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[cfg(unix)]
fn create_private_dir(path: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::DirBuilderExt;

    let mut builder = fs::DirBuilder::new();
    builder.mode(0o700);
    match builder.create(path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(not(unix))]
fn create_private_dir(path: &Path) -> std::io::Result<bool> {
    match fs::create_dir(path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

fn is_wav(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("wav") || extension.eq_ignore_ascii_case("wave")
        })
}

/// Resolves `path` to a WAV path, exporting non-WAV sources with the cancellable
/// `helper::preview_audio` decoder. `stop` is forwarded to the helper; a stopped export is
/// reported as [`ResolveError::Stopped`] and its temporary folder is removed as soon as the
/// helper returns.
pub(super) fn resolve(path: &Path, stop: &AtomicBool) -> Result<Resolved, ResolveError> {
    if stop.load(Ordering::Acquire) {
        return Err(ResolveError::Stopped);
    }
    if is_wav(path) {
        return Ok(Resolved::Direct(path.to_path_buf()));
    }
    let temp = match TempFile::create() {
        Ok(temp) => temp,
        Err(error) => return Err(ResolveError::Failed(error)),
    };
    let exported = scrawl_capture::helper::preview_audio(path, temp.file(), stop);
    if stop.load(Ordering::Acquire) {
        return Err(ResolveError::Stopped);
    }
    match exported {
        Ok(()) => Ok(Resolved::Temp(Arc::new(temp))),
        Err(error) => {
            if stop.load(Ordering::Acquire) {
                Err(ResolveError::Stopped)
            } else {
                Err(ResolveError::Failed(format!(
                    "could not decode audio: {error}"
                )))
            }
        }
    }
}
