//! Shared bounded cleanup of abandoned `.clip-staging` recording bundles
//! for macOS, Linux and Windows.
//!
//! Failed muxing or saving keeps the staging bundle as the only copy with
//! audio for a 24 hour recovery window. A startup hook and an hourly worker
//! (also nudged when a recording begins or delivery keeps a bundle) delete
//! only staging bundles older than that window. Live recordings, bundles
//! still finishing, bundles being delivered, freshly touched failures, both
//! sides of symlinks, and anything outside the staging root are untouched.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

/// How long a failed recording bundle remains recoverable before its
/// staging copy is removed.
pub(crate) const RECOVERY_WINDOW: Duration = Duration::from_secs(24 * 60 * 60);
/// Background sweep cadence while any staging bundle remains.
const SWEEP_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// Bundles currently being delivered on a `hex-recording-card` worker.
static DELIVERING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Keeps a staging bundle protected from the sweeper until delivery ends.
pub(crate) struct DeliveryLive(PathBuf);

impl DeliveryLive {
    pub(crate) fn protect(path: PathBuf) -> Self {
        DELIVERING
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(path.clone());
        Self(path)
    }
}

impl Drop for DeliveryLive {
    fn drop(&mut self) {
        DELIVERING
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .retain(|path| path != &self.0);
    }
}

/// The production staging root, without creating it.
fn production_root() -> Option<PathBuf> {
    let support = crate::app_paths::support_dir().ok()?;
    Some(crate::capture_host::CaptureHost::recording_staging_dir(
        support,
    ))
}

/// The production startup hook: installs the sweep nudge used when a new
/// recording starts, then sweeps any preexisting abandoned staging bundles.
/// Called on macOS by `screenshots::recording::cleanup_abandoned_startup` and
/// on Linux/Windows by `capture_host::staging::startup`.
pub(crate) fn startup() {
    crate::capture_host::CaptureHost::set_recording_staging_hook(ensure_sweeper);
    ensure_sweeper();
}

/// Starts the hourly sweeper if a staging root exists and has candidate
/// bundle directories; otherwise does no work and leaves no worker behind.
pub(crate) fn ensure_sweeper() {
    if SWEEPING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let Some(root) = production_root() else {
        SWEEPING.store(false, Ordering::Release);
        return;
    };
    if !has_candidates(&root) {
        SWEEPING.store(false, Ordering::Release);
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("hex-recording-staging-sweep".into())
        .spawn(move || {
            loop {
                let removed = sweep_root(&root, SystemTime::now(), &live_bundles());
                if removed > 0 {
                    tracing::info!(removed, "cleaned abandoned recording staging bundles");
                }
                if !has_candidates(&root) {
                    break;
                }
                std::thread::sleep(SWEEP_INTERVAL);
            }
            SWEEPING.store(false, Ordering::Release);
            if has_candidates(&root) {
                ensure_sweeper();
            }
        });
    if spawned.is_err() {
        SWEEPING.store(false, Ordering::Release);
        tracing::warn!(
            code = "staging_sweep_worker_failed",
            "could not start recording staging sweep"
        );
    }
}

/// Called after a recording delivery ends. A kept failure's 24 hour window
/// starts now; then the bounded worker sweeps while any staging entries exist.
pub(crate) fn after_delivery(bundle: &Path) {
    if !is_clip_staging(bundle) {
        return;
    }
    if is_real_dir(bundle) {
        start_recovery_window(bundle);
    }
    ensure_sweeper();
}

static SWEEPING: AtomicBool = AtomicBool::new(false);

/// Refresh the staging bundle's directory time so its 24 hour recovery
/// window begins when delivery failed or intentionally kept it.
pub(super) fn start_recovery_window(bundle: &Path) {
    if !is_real_dir(bundle) {
        return;
    }
    if let Ok(dir) = open_dir_for_times(bundle) {
        let _ = dir.set_modified(SystemTime::now());
    }
}

/// Opens a directory so its modified time can be set. Windows only opens a
/// directory with backup semantics, and setting times needs write-attributes
/// access.
#[cfg(windows)]
fn open_dir_for_times(path: &Path) -> std::io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

#[cfg(not(windows))]
fn open_dir_for_times(path: &Path) -> std::io::Result<fs::File> {
    fs::File::open(path)
}

/// Whether `bundle` sits directly under a `.clip-staging` parent leaf.
pub(crate) fn is_clip_staging(bundle: &Path) -> bool {
    bundle
        .parent()
        .and_then(|parent| parent.file_name())
        .is_some_and(|name| name == ".clip-staging")
}

/// A staging bundle is a real directory (never a symlink) named like
/// `<unix-ms>-<128 random bits>.hexannotation`.
fn is_bundle_name(name: &str) -> bool {
    let suffix = format!(".{}", scrawl_capture::bundle::EXTENSION);
    let Some(stem) = name.strip_suffix(&suffix) else {
        return false;
    };
    let Some((stamp, random)) = stem.split_once('-') else {
        return false;
    };
    !stamp.is_empty()
        && stamp.bytes().all(|byte| byte.is_ascii_digit())
        && random.len() == 32
        && random.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Only a real `.clip-staging` bundle directory with the capture host's
/// bundle name may be removed; symlinks, exports and other paths are refused.
pub(crate) fn is_staging_bundle(bundle: &Path) -> bool {
    let Some(parent) = bundle.parent() else {
        return false;
    };
    if parent.file_name().and_then(|name| name.to_str()) != Some(".clip-staging") {
        return false;
    }
    is_real_dir(parent)
        && is_real_dir(bundle)
        && bundle
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(is_bundle_name)
}

/// Removes a verified staging bundle only; returns an error for non-staging
/// paths or a failed removal.
pub(crate) fn remove_staging_bundle(bundle: &Path) -> std::io::Result<()> {
    if !is_staging_bundle(bundle) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a recording staging bundle",
        ));
    }
    fs::remove_dir_all(bundle)
}

fn is_real_dir(path: &Path) -> bool {
    matches!(
        fs::symlink_metadata(path),
        Ok(meta) if meta.file_type().is_dir() && !meta.file_type().is_symlink()
    )
}

fn is_temp_wav_name(name: &str) -> bool {
    name.starts_with("scrawl-clip-audio-") && name.ends_with(".wav")
}

fn is_real_file(path: &Path) -> bool {
    matches!(
        fs::symlink_metadata(path),
        Ok(meta) if meta.file_type().is_file() && !meta.file_type().is_symlink()
    )
}

fn has_candidates(root: &Path) -> bool {
    if !is_real_dir(root) {
        return false;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            return false;
        };
        (is_bundle_name(&name) && is_real_dir(&entry.path()))
            || (is_temp_wav_name(&name) && is_real_file(&entry.path()))
    })
}

/// The newest modification among the bundle directory and its direct,
/// non-symlink entries. Symlinks are never followed.
fn bundle_modified(bundle: &Path, fallback: Option<SystemTime>) -> Option<SystemTime> {
    let mut newest = fallback;
    let Ok(entries) = fs::read_dir(bundle) else {
        return newest;
    };
    for entry in entries.flatten() {
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if newest.is_none_or(|current| modified > current) {
            newest = Some(modified);
        }
    }
    newest
}

fn live_bundles() -> Vec<PathBuf> {
    let mut live = DELIVERING
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let snapshot = crate::capture_host::snapshot();
    if let Some(recording) = snapshot.recording {
        live.push(recording.bundle);
    }
    live.extend(snapshot.finishing.into_iter().map(|clip| clip.bundle));
    live
}

/// Deletes staging bundle directories in `root` at least `RECOVERY_WINDOW`
/// old at `now`, skipping `live` bundles, symlinks and non-bundle entries.
/// Returns the number of bundle directories removed.
fn sweep_root(root: &Path, now: SystemTime, live: &[PathBuf]) -> usize {
    if !is_real_dir(root) {
        return 0;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let is_temp_wav = is_temp_wav_name(&name);
        if !is_bundle_name(&name) && !is_temp_wav {
            continue;
        }
        let path = root.join(&name);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if is_temp_wav {
            if !meta.file_type().is_file() {
                continue;
            }
            let Ok(modified) = meta.modified() else {
                continue;
            };
            let Ok(age) = now.duration_since(modified) else {
                continue;
            };
            if age >= RECOVERY_WINDOW && fs::remove_file(&path).is_ok() {
                removed += 1;
            }
            continue;
        }
        if !meta.file_type().is_dir() {
            continue;
        }
        if live.iter().any(|live_path| live_path == &path) {
            continue;
        }
        let Some(modified) = bundle_modified(&path, meta.modified().ok()) else {
            continue;
        };
        let Ok(age) = now.duration_since(modified) else {
            continue;
        };
        if age < RECOVERY_WINDOW {
            continue;
        }
        match fs::remove_dir_all(&path) {
            Ok(()) => removed += 1,
            Err(_) => {
                tracing::warn!(
                    code = "staging_sweep_remove_failed",
                    "could not remove abandoned recording staging"
                );
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle_name(stamp: u128) -> String {
        format!(
            "{stamp}-{:032x}.{}",
            0x1234_5678_9abc_def0_1234_5678_9abc_def0u128,
            scrawl_capture::bundle::EXTENSION
        )
    }

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "hex-recording-staging-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos())
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn bundle(root: &Path, stamp: u128) -> PathBuf {
        let dir = root.join(bundle_name(stamp));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("recording.mp4"), b"movie").unwrap();
        fs::write(dir.join("audio.wav"), b"audio").unwrap();
        dir
    }

    #[test]
    fn sweep_removes_only_old_real_staging_bundles() {
        let root = temp_root("window");
        let old = bundle(&root, 1_700_000_000_000);
        let fresh = bundle(&root, 1_700_000_001_000);
        let unrelated = root.join("notes");
        fs::create_dir_all(&unrelated).unwrap();
        fs::write(root.join("export.mp4"), b"export").unwrap();
        let created = SystemTime::now();
        let before = sweep_root(
            &root,
            created + RECOVERY_WINDOW - Duration::from_secs(60),
            &[],
        );
        assert_eq!(before, 0);
        assert!(old.exists() && fresh.exists());
        let removed = sweep_root(
            &root,
            created + RECOVERY_WINDOW + Duration::from_secs(60),
            &[],
        );
        assert_eq!(removed, 2);
        assert!(!old.exists() && !fresh.exists());
        assert!(unrelated.exists(), "unrelated directory untouched");
        assert!(root.join("export.mp4").exists(), "exports untouched");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sweep_protects_live_bundles_until_delivery_releases_them() {
        let root = temp_root("live");
        let live_bundle = bundle(&root, 1_700_000_000_000);
        let guard = DeliveryLive::protect(live_bundle.clone());
        let later = SystemTime::now() + RECOVERY_WINDOW * 2;
        assert_eq!(sweep_root(&root, later, &live_bundles()), 0);
        assert!(live_bundle.exists());
        drop(guard);
        assert_eq!(sweep_root(&root, later, &live_bundles()), 1);
        assert!(!live_bundle.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn sweep_never_follows_symlinks_or_touches_export_targets() {
        use std::os::unix::fs::symlink;
        let base = temp_root("symlink");
        let root = base.join(".clip-staging");
        fs::create_dir_all(&root).unwrap();
        let export_dir = base.join("exports");
        fs::create_dir_all(&export_dir).unwrap();
        let export = export_dir.join("Hex Recording.mp4");
        fs::write(&export, b"export").unwrap();

        let old = bundle(&root, 1_700_000_000_000);
        symlink(&export_dir, old.join("linked-export")).unwrap();

        let outside = base.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep.txt"), b"keep").unwrap();
        let linked_entry = root.join(bundle_name(1_700_000_000_001));
        symlink(&outside, &linked_entry).unwrap();

        let symlinked_root = base.join("linked-staging");
        symlink(&root, &symlinked_root).unwrap();

        let later = SystemTime::now() + RECOVERY_WINDOW * 2;
        assert_eq!(sweep_root(&symlinked_root, later, &[]), 0);
        assert!(old.exists(), "a symlinked root is never followed");
        assert_eq!(sweep_root(&root, later, &[]), 1);
        assert!(!old.exists());
        assert!(
            export_dir.exists() && export.is_file(),
            "export target kept"
        );
        assert!(outside.join("keep.txt").is_file(), "outside target kept");
        assert!(
            fs::symlink_metadata(&linked_entry).is_ok(),
            "symlinked entry itself is skipped, not followed"
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn start_recovery_window_restarts_the_window_for_a_failed_bundle() {
        let root = temp_root("touch");
        let failed = bundle(&root, 1_700_000_000_000);
        let old = SystemTime::now() - RECOVERY_WINDOW * 2;
        open_dir_for_times(&failed)
            .unwrap()
            .set_modified(old)
            .unwrap();
        start_recovery_window(&failed);
        let now = SystemTime::now();
        assert_eq!(
            sweep_root(&root, now + RECOVERY_WINDOW - Duration::from_secs(60), &[]),
            0,
            "freshly kept failure remains recoverable"
        );
        assert_eq!(
            sweep_root(&root, now + RECOVERY_WINDOW + Duration::from_secs(60), &[]),
            1
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn staging_cleanup_requires_a_real_staging_bundle_name() {
        let base = temp_root("names");
        let staging = base.join(".clip-staging");
        let real = staging.join(bundle_name(1_700_000_000_000));
        fs::create_dir_all(&real).unwrap();
        assert!(is_clip_staging(&real));
        assert!(is_staging_bundle(&real));
        remove_staging_bundle(&real).unwrap();
        assert!(!real.exists());
        let ordinary = base.join("ordinary.hexannotation");
        fs::create_dir_all(&ordinary).unwrap();
        assert!(!is_staging_bundle(&ordinary));
        assert!(remove_staging_bundle(&ordinary).is_err());
        assert!(ordinary.is_dir());
        let invalid_name = staging.join("not-a-staging-bundle.hexannotation");
        fs::create_dir_all(&invalid_name).unwrap();
        assert!(!is_staging_bundle(&invalid_name));
        assert!(!is_clip_staging(Path::new(
            "annotations/125000.hexannotation"
        )));
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn staging_cleanup_refuses_symlinked_directories() {
        use std::os::unix::fs::symlink;
        let base = temp_root("symlink-names");
        let real_staging = base.join("real").join(".clip-staging");
        let bundle = real_staging.join(bundle_name(1_700_000_000_000));
        fs::create_dir_all(&bundle).unwrap();
        let linked_parent = base.join("linked");
        fs::create_dir_all(&linked_parent).unwrap();
        symlink(&real_staging, linked_parent.join(".clip-staging")).unwrap();
        assert!(!is_staging_bundle(
            &linked_parent
                .join(".clip-staging")
                .join(bundle_name(1_700_000_000_000))
        ));
        let linked_bundle = real_staging.join(bundle_name(1_700_000_000_001));
        symlink(&bundle, &linked_bundle).unwrap();
        assert!(!is_staging_bundle(&linked_bundle));
        assert!(remove_staging_bundle(&linked_bundle).is_err());
        assert!(bundle.is_dir());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn scanning_a_missing_staging_root_creates_nothing() {
        let base = std::env::temp_dir().join(format!(
            "hex-recording-scan-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos())
        ));
        let _ = fs::remove_dir_all(&base);
        assert!(!has_candidates(&base));
        assert!(!base.exists(), "scanning must not create the staging root");
        let _ = fs::remove_dir_all(&base);
    }
}
