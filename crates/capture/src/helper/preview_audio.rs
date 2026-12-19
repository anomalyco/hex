//! 48 kHz stereo PCM extraction for the recording editor's audio preview.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Result, bail, ensure};

use super::{os, path, paths_alias, run_program_with_stop};

const PREVIEW_AUDIO_TIMEOUT: Duration = Duration::from_secs(120);

/// Extracts `movie`'s audio into `wav` as 48 kHz stereo 16-bit PCM for editor playback.
///
/// Refuses to replace an existing `wav`, writes through a private sibling and only publishes it
/// once complete. Stops and reaps the helper when `stop` is set or extraction times out,
/// removing the temporary output in both cases.
pub fn preview_audio(movie: &Path, wav: &Path, stop: &AtomicBool) -> Result<()> {
    validate(movie, wav)?;
    if stop.load(Ordering::Relaxed) {
        bail!("preview audio stopped");
    }
    let helper = path()?;
    let partial = partial_path(wav);
    let _cleanup = RemoveOnDrop(partial.clone());
    let args = [os("preview-audio"), movie.as_os_str(), partial.as_os_str()];
    let _: serde_json::Value =
        run_program_with_stop(&helper, &args, PREVIEW_AUDIO_TIMEOUT, Some(stop))?;
    publish(&partial, wav)?;
    Ok(())
}

fn validate(movie: &Path, wav: &Path) -> Result<()> {
    ensure!(movie.is_file(), "the movie is not a file");
    ensure!(
        std::fs::symlink_metadata(wav).is_err(),
        "the audio output already exists"
    );
    ensure!(
        !paths_alias(wav, movie),
        "the audio output cannot replace the movie"
    );
    Ok(())
}

fn partial_path(wav: &Path) -> PathBuf {
    let name = wav.file_name().map_or_else(
        || "preview.wav".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let folder = wav
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    loop {
        let candidate = folder.join(format!(
            ".{name}.preview-{}.wav",
            crate::pipeline::make_bundle_id()
        ));
        if std::fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
}

fn publish(from: &Path, to: &Path) -> Result<()> {
    ensure!(
        std::fs::symlink_metadata(to).is_err(),
        "the audio output already exists"
    );
    std::fs::hard_link(from, to)
        .map_err(|_| anyhow::anyhow!("could not publish the preview audio"))?;
    let _ = std::fs::remove_file(from);
    Ok(())
}

struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
