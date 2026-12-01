//! On-demand download and SHA-256 verification of the 3D-Speaker CAM++ ONNX
//! model used by Labs › Speaker names.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use color_eyre::eyre::{Result, bail};
use fs2::FileExt;

pub(super) struct PinnedModel {
    #[cfg_attr(test, allow(dead_code))]
    pub(super) url: &'static str,
    pub(super) name: &'static str,
    pub(super) bytes: u64,
    pub(super) sha256: &'static str,
}

#[cfg_attr(test, allow(dead_code))]
pub(super) const CAMPPLUS: PinnedModel = PinnedModel {
    url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx",
    name: "3dspeaker_campplus",
    bytes: 28_281_165,
    sha256: "53cab20ba8f2eb2f6e2d89ecc18e88ef3222169b61b4419cbc13666744a4574b",
};

impl PinnedModel {
    pub(super) fn verified_path(&self, folder: &Path) -> PathBuf {
        let pin = self.sha256.get(..16).unwrap_or(self.sha256);
        folder.join(format!("{}.{pin}.onnx", self.name))
    }

    fn partial_path(&self, folder: &Path) -> PathBuf {
        let pin = self.sha256.get(..16).unwrap_or(self.sha256);
        folder.join(format!("{}.{pin}.onnx.partial", self.name))
    }

    fn has_expected_size(&self, path: &Path) -> bool {
        fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() == self.bytes)
    }
}

/// Returns the verified ONNX path if already present on disk; otherwise starts
/// a single non-blocking background download (outside tests) and returns `None`.
pub(super) fn installed_or_kick_background() -> Option<PathBuf> {
    #[cfg(test)]
    {
        None
    }
    #[cfg(not(test))]
    {
        background::installed_or_kick()
    }
}

#[cfg(not(test))]
mod background {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    use color_eyre::eyre::Result;

    use super::{CAMPPLUS, PinnedModel, install};
    use crate::desktop::process_exit::quitting;
    use crate::net::{self, Download};

    const USER_AGENT: &str = concat!("hex/", env!("HEX_BUILD_VERSION"));
    const RETRY_COOLDOWN: Duration = Duration::from_secs(60);
    static FETCHING: AtomicBool = AtomicBool::new(false);
    static LAST_FAILURE: Mutex<Option<Instant>> = Mutex::new(None);

    pub(super) fn installed_or_kick() -> Option<PathBuf> {
        let folder = crate::transcription::models::models_dir()
            .ok()?
            .join("speakers");
        let verified = CAMPPLUS.verified_path(&folder);
        if CAMPPLUS.has_expected_size(&verified) {
            return Some(verified);
        }
        kick(folder);
        None
    }

    fn kick(folder: PathBuf) {
        if quitting()
            || LAST_FAILURE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some_and(|at| at.elapsed() < RETRY_COOLDOWN)
            || FETCHING
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return;
        }
        if thread::Builder::new()
            .name("hex-speaker-model".into())
            .spawn(move || {
                let res = install(&CAMPPLUS, &folder, |partial| fetch(&CAMPPLUS, partial));
                FETCHING.store(false, Ordering::Release);
                match res {
                    Ok(_) => *LAST_FAILURE.lock().unwrap_or_else(|e| e.into_inner()) = None,
                    Err(error) if !quitting() => {
                        *LAST_FAILURE.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some(Instant::now());
                        tracing::debug!(%error, "background speaker model download did not finish");
                    }
                    Err(_) => {}
                }
            })
            .is_err()
        {
            FETCHING.store(false, Ordering::Release);
        }
    }

    fn fetch(model: &PinnedModel, partial: &Path) -> Result<()> {
        let canceled = AtomicBool::new(quitting());
        let req = Download {
            url: model.url,
            user_agent: USER_AGENT,
            size: Some(model.bytes),
            canceled: Some(&canceled),
        };
        net::download(&req, partial, |_| {
            if quitting() {
                canceled.store(true, Ordering::Relaxed);
            }
        })
    }
}

pub(super) fn install(
    model: &PinnedModel,
    folder: &Path,
    fetch: impl FnOnce(&Path) -> Result<()>,
) -> Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let lock = File::create(folder.join(".install.lock"))?;
    if lock.try_lock_exclusive().is_err() {
        bail!("speaker model download is already in progress");
    }
    let verified = model.verified_path(folder);
    if model.has_expected_size(&verified) {
        return Ok(verified);
    }
    if verified.exists() {
        let _ = fs::remove_file(&verified);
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
        tracing::warn!("speaker embedding model checksum mismatch; discarding partial download");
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

    #[test]
    fn replaces_truncated_verified_file_and_oversized_partial() {
        let folder = scratch_dir("truncated");
        let verified = FAKE_PIN.verified_path(&folder);
        let partial = FAKE_PIN.partial_path(&folder);
        fs::write(&verified, b"short").unwrap();
        fs::write(&partial, b"oversized partial payload").unwrap();

        let installed = install(&FAKE_PIN, &folder, |target| {
            assert!(!target.exists(), "oversized partial must be cleared first");
            fs::write(target, b"hello world")?;
            Ok(())
        })
        .unwrap();
        assert_eq!(fs::read(&installed).unwrap(), b"hello world");
        let _ = fs::remove_dir_all(&folder);
    }
}
