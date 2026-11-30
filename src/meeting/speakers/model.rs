//! On-demand download and SHA-256 verification of the 3D-Speaker CAM++ ONNX
//! model used by Labs › Speaker names.
//!
//! Kept outside git as a 27.0 MB Apache-2.0 ONNX file under
//! `<models>/speakers/`, fetched through `crate::net` into a resumable
//! `.partial` file only when `labs::meeting_speaker_names()` is enabled.
//! When offline or before the download finishes, speaker naming falls back to
//! Phase 1 floor-only attribution without failing the meeting.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(test))]
use std::thread;

use color_eyre::eyre::{Result, bail};
use fs2::FileExt;

#[cfg(not(test))]
use crate::net::{self, Download};

pub(super) struct PinnedModel {
    #[cfg_attr(test, allow(dead_code))]
    pub(super) url: &'static str,
    pub(super) name: &'static str,
    pub(super) bytes: u64,
    pub(super) sha256: &'static str,
}

/// 3D-Speaker `CAM++` (`speech_campplus_sv_zh_en_16k-common_advanced`),
/// 7.18 M parameters, 192-d speaker embedding, Apache-2.0 license.
pub(super) const CAMPPLUS: PinnedModel = PinnedModel {
    url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx",
    name: "3dspeaker_campplus",
    bytes: 28_281_165,
    sha256: "53cab20ba8f2eb2f6e2d89ecc18e88ef3222169b61b4419cbc13666744a4574b",
};

const USER_AGENT: &str = concat!("hex/", env!("HEX_BUILD_VERSION"));

static BACKGROUND_FETCHING: AtomicBool = AtomicBool::new(false);

impl PinnedModel {
    pub(super) fn verified_path(&self, folder: &Path) -> PathBuf {
        let pin = self.sha256.get(..16).unwrap_or(self.sha256);
        folder.join(format!("{}.{pin}.onnx", self.name))
    }

    fn partial_path(&self, folder: &Path) -> PathBuf {
        let pin = self.sha256.get(..16).unwrap_or(self.sha256);
        folder.join(format!("{}.{pin}.onnx.partial", self.name))
    }
}

fn speakers_models_folder() -> Result<PathBuf> {
    Ok(crate::transcription::models::models_dir()?.join("speakers"))
}

#[cfg(test)]
fn override_model_path() -> Option<PathBuf> {
    std::env::var_os("HEX_SPEAKER_MODEL_PATH")
        .map(PathBuf::from)
        .filter(|path| path.is_file())
}

/// Returns the verified ONNX path if already present on disk; otherwise starts
/// a single non-blocking background download (outside tests) and returns `None`.
pub(super) fn installed_or_kick_background() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(path) = override_model_path() {
        return Some(path);
    }
    let folder = speakers_models_folder().ok()?;
    let verified = CAMPPLUS.verified_path(&folder);
    if verified.is_file() {
        return Some(verified);
    }
    #[cfg(not(test))]
    kick_background_download();
    None
}

/// Ensures the verified ONNX model is present on disk for final meeting
/// transcription, downloading it through `crate::net` if missing. Returns
/// `None` when offline so Phase 1 naming still completes cleanly.
pub(super) fn ensure_installed() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(path) = override_model_path() {
        return Some(path);
    }
    #[cfg(test)]
    {
        let folder = speakers_models_folder().ok()?;
        let verified = CAMPPLUS.verified_path(&folder);
        verified.is_file().then_some(verified)
    }
    #[cfg(not(test))]
    {
        let folder = speakers_models_folder().ok()?;
        let verified = CAMPPLUS.verified_path(&folder);
        if verified.is_file() {
            return Some(verified);
        }
        match install(&CAMPPLUS, &folder, |partial| {
            fetch_over_https(&CAMPPLUS, partial)
        }) {
            Ok(path) => Some(path),
            Err(error) => {
                tracing::debug!(%error, "speaker embedding model unavailable; using floor-only naming");
                None
            }
        }
    }
}

#[cfg(not(test))]
pub(super) fn kick_background_download() {
    if BACKGROUND_FETCHING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let spawned = thread::Builder::new()
        .name("hex-speaker-model".into())
        .spawn(|| {
            struct Reset;
            impl Drop for Reset {
                fn drop(&mut self) {
                    BACKGROUND_FETCHING.store(false, Ordering::Release);
                }
            }
            let _reset = Reset;
            let Ok(folder) = speakers_models_folder() else {
                return;
            };
            if let Err(error) = install(&CAMPPLUS, &folder, |partial| {
                fetch_over_https(&CAMPPLUS, partial)
            }) {
                tracing::debug!(%error, "background speaker model download did not finish");
            }
        });
    if spawned.is_err() {
        BACKGROUND_FETCHING.store(false, Ordering::Release);
    }
}

#[cfg(not(test))]
fn fetch_over_https(model: &PinnedModel, partial: &Path) -> Result<()> {
    let request = Download {
        url: model.url,
        user_agent: USER_AGENT,
        size: Some(model.bytes),
        canceled: None,
    };
    net::download(&request, partial, |_| {})
}

pub(super) fn install(
    model: &PinnedModel,
    folder: &Path,
    fetch: impl FnOnce(&Path) -> Result<()>,
) -> Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let lock = File::create(folder.join(".install.lock"))?;
    lock.lock_exclusive()?;

    let verified = model.verified_path(folder);
    if verified.is_file() {
        return Ok(verified);
    }

    let partial = model.partial_path(folder);
    if fs::metadata(&partial).is_ok_and(|meta| meta.len() > model.bytes) {
        fs::remove_file(&partial)?;
    }
    fetch(&partial)?;
    if let Err(error) = verify(model, &partial) {
        let _ = fs::remove_file(&partial);
        return Err(error);
    }
    fs::rename(&partial, &verified)?;
    crate::durable::sync_directory(folder)?;
    Ok(verified)
}

fn verify(model: &PinnedModel, path: &Path) -> Result<()> {
    let length = fs::metadata(path)?.len();
    if length != model.bytes {
        bail!(
            "downloaded {length} bytes for the speaker model, expected {}",
            model.bytes
        );
    }
    if crate::transcription::models::sha256_hex(path, None)? != model.sha256 {
        bail!("checksum mismatch for the speaker model");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    const FAKE_PIN: PinnedModel = PinnedModel {
        url: "https://example.invalid/model.onnx",
        name: "test_speaker_model",
        bytes: 11,
        // sha256("hello world")
        sha256: "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9",
    };

    fn scratch_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hex-speaker-model-{tag}-{}-{}",
            std::process::id(),
            crate::desktop::events::now_ms()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resumes_partial_verifies_sha256_and_renames_atomically() {
        let _used = BACKGROUND_FETCHING.load(Ordering::Relaxed);
        let _ua = USER_AGENT;
        let folder = scratch_dir("ok");
        let partial = FAKE_PIN.partial_path(&folder);
        fs::write(&partial, b"hello ").unwrap();

        let installed = install(&FAKE_PIN, &folder, |target| {
            let mut f = fs::OpenOptions::new().append(true).open(target)?;
            f.write_all(b"world")?;
            Ok(())
        })
        .unwrap();
        assert_eq!(fs::read(&installed).unwrap(), b"hello world");
        assert!(!partial.exists());
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn rejects_bad_checksum_and_removes_corrupt_partial() {
        let folder = scratch_dir("bad");
        let partial = FAKE_PIN.partial_path(&folder);
        let err = install(&FAKE_PIN, &folder, |target| {
            fs::write(target, b"wrong bytes")?;
            Ok(())
        });
        assert!(err.is_err());
        assert!(!partial.exists());
        assert!(!FAKE_PIN.verified_path(&folder).exists());
        let _ = fs::remove_dir_all(&folder);
    }
}
