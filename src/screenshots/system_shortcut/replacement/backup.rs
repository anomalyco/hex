//! Durable, owner-only backup for the macOS screenshot shortcut replacement.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, anyhow, bail, ensure};

use super::Backup;

const FILE_NAME: &str = "screenshot-shortcuts-backup.json";

pub(super) fn path() -> Result<PathBuf> {
    let support = crate::app_paths::support_dir()
        .map_err(|error| anyhow!("could not locate Hex's support folder: {error}"))?;
    Ok(support.join(FILE_NAME))
}

/// Whether anything occupies the backup path. A corrupt, unreadable, or
/// non-file entry still counts so it is never overwritten by accident.
pub(super) fn exists(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(_) => true,
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        Err(_) => true,
    }
}

pub(super) fn load(path: &Path) -> Result<Backup> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            bail!("no macOS screenshot shortcut backup exists")
        }
        Err(error) => {
            return Err(error)
                .with_context(|| format!("could not inspect backup {}", path.display()));
        }
    };
    ensure!(
        metadata.file_type().is_file(),
        "backup {} is not a regular file",
        path.display()
    );
    ensure!(
        metadata.permissions().mode() & 0o077 == 0,
        "backup {} is not owner-only",
        path.display()
    );
    let bytes =
        fs::read(path).with_context(|| format!("could not read backup {}", path.display()))?;
    let backup: Backup = serde_json::from_slice(&bytes)
        .map_err(|error| anyhow!("backup {} is corrupt: {error}", path.display()))?;
    backup
        .validate()
        .map_err(|error| anyhow!("backup {} is invalid: {error}", path.display()))?;
    Ok(backup)
}

pub(super) fn write_new(path: &Path, backup: &Backup) -> Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| anyhow!("backup path {} has no parent folder", path.display()))?;
    crate::app_paths::create_private_dir(parent)
        .with_context(|| format!("could not prepare {}", parent.display()))?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| anyhow!("backup path {} has no file name", path.display()))?;
    let bytes = serde_json::to_vec_pretty(backup)?;
    let (temp_path, mut file) = create_temp(parent, file_name)?;
    let mut guard = TempGuard {
        path: Some(temp_path.clone()),
    };
    prepare_temp(&mut file, &bytes)?;
    drop(file);
    match fs::hard_link(&temp_path, path) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            bail!(
                "a macOS screenshot shortcut backup already exists at {}",
                path.display()
            );
        }
        Err(error) => {
            return Err(error)
                .with_context(|| format!("could not create backup {}", path.display()));
        }
    }
    match fs::remove_file(&temp_path) {
        Ok(()) => {
            guard.path = None;
        }
        Err(error) => {
            tracing::warn!(
                path = %temp_path.display(),
                %error,
                "could not remove temporary shortcut backup"
            );
        }
    }
    sync_parent(parent);
    Ok(())
}

pub(super) fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("could not remove backup {}", path.display()));
        }
    }
    if let Some(parent) = path.parent() {
        sync_parent(parent);
    }
    Ok(())
}

fn create_temp(parent: &Path, file_name: &str) -> Result<(PathBuf, File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for _ in 0..16 {
        let temp = parent.join(format!(
            ".{file_name}.tmp-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        match options.open(&temp) {
            Ok(file) => return Ok((temp, file)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(error).with_context(|| {
                    format!("could not create temporary backup in {}", parent.display())
                });
            }
        }
    }
    bail!(
        "could not allocate a temporary backup file in {}",
        parent.display()
    );
}

fn prepare_temp(file: &mut File, bytes: &[u8]) -> Result<()> {
    file.set_permissions(fs::Permissions::from_mode(0o600))
        .context("could not make the shortcut backup owner-only")?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.permissions().mode() & 0o777 == 0o600,
        "the shortcut backup is not owner-only"
    );
    file.write_all(bytes)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

fn sync_parent(parent: &Path) {
    match File::open(parent) {
        Ok(directory) => {
            if let Err(error) = directory.sync_all() {
                tracing::warn!(path = %parent.display(), %error, "could not sync shortcut backup folder");
            }
        }
        Err(error) => {
            tracing::warn!(path = %parent.display(), %error, "could not open shortcut backup folder to sync");
        }
    }
}

struct TempGuard {
    path: Option<PathBuf>,
}

impl Drop for TempGuard {
    fn drop(&mut self) {
        if let Some(path) = self.path.take()
            && let Err(error) = fs::remove_file(&path)
            && error.kind() != ErrorKind::NotFound
        {
            tracing::warn!(path = %path.display(), %error, "could not remove temporary shortcut backup");
        }
    }
}
