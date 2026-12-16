//! Owner-only storage, atomic index publication, identity checks, and pruning
//! for the private screenshot archive.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::{
    ArchiveDraft, ArchiveEntry, ArchiveFormat, ArchiveLimits, ArchiveOwnership, ArchivePruneReport,
    ArchiveRemoval, ArchiveRetention, INDEX, MAX_CAPTURE_ID_BYTES, MAX_INDEX_BYTES,
    MAX_ORIGINAL_BYTES, MAX_PREVIEW_BYTES, ORIGINALS, PRESERVED, PREVIEWS, STAGING, VERSION,
};

static NEXT_STAGING: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
struct FileIdentity {
    len: u64,
    modified_ns: u64,
    #[serde(default)]
    created_ns: u64,
    #[serde(default)]
    dev: u64,
    #[serde(default)]
    ino: u64,
    #[serde(default)]
    changed_ns: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct PrivateEntry {
    id: u64,
    capture_id: String,
    at_ms: u64,
    format: ArchiveFormat,
    ownership: ArchiveOwnership,
    /// Relative to the archive folder: `originals/<id>.<ext>`.
    original: String,
    /// Relative to the archive folder: `previews/<id>.png`.
    preview: String,
    original_bytes: u64,
    preview_bytes: u64,
    original_identity: FileIdentity,
    preview_identity: FileIdentity,
}

impl PrivateEntry {
    fn bytes(&self) -> u64 {
        self.original_bytes.saturating_add(self.preview_bytes)
    }

    fn public(&self, folder: &Path) -> ArchiveEntry {
        ArchiveEntry {
            id: self.id,
            at_ms: self.at_ms,
            original: folder.join(&self.original),
            thumbnail: folder.join(&self.preview),
        }
    }
}

#[derive(Deserialize, Serialize)]
struct Saved {
    version: u32,
    next_id: u64,
    entries: Vec<PrivateEntry>,
}

#[derive(Default)]
struct PreparedRemoval {
    delete: Vec<PathBuf>,
    /// (original path, preserved path) moved aside because its identity changed.
    moved: Vec<(PathBuf, PathBuf)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PathInspection {
    Missing,
    Matches,
    Changed,
}

/// The private archive's index and media in one owner-only folder.
#[derive(Debug)]
pub struct ArchiveStore {
    folder: PathBuf,
    next_id: u64,
    entries: Vec<PrivateEntry>,
    limits: ArchiveLimits,
}

impl ArchiveStore {
    /// Opens the private archive under `folder`, recovering interrupted writes
    /// and orphaned files when the index was readable.
    pub fn open(folder: PathBuf) -> Self {
        Self::open_with_limits(folder, ArchiveLimits::default())
    }

    /// Opens with explicit caps (used by tests and for budget sign-off).
    pub fn open_with_limits(folder: PathBuf, limits: ArchiveLimits) -> Self {
        let mut store = Self {
            folder,
            next_id: 1,
            entries: Vec::new(),
            limits,
        };
        let index = store.folder.join(INDEX);
        let too_big = fs::metadata(&index).is_ok_and(|meta| meta.len() > MAX_INDEX_BYTES);
        let mut index_readable = true;
        match fs::read(&index) {
            Ok(_) if too_big => {
                store.preserve_corrupt();
                index_readable = false;
            }
            Ok(bytes) => match serde_json::from_slice::<Saved>(&bytes) {
                Ok(saved) if saved.version == VERSION => {
                    let mut next_id = saved.next_id.max(1);
                    let mut entries = Vec::new();
                    for entry in saved.entries {
                        if valid_saved_entry(&entry) {
                            next_id = next_id.max(entry.id.saturating_add(1));
                            entries.push(entry);
                        }
                    }
                    entries.sort_by_key(|entry| (entry.at_ms, entry.id));
                    store.next_id = next_id;
                    store.entries = entries;
                }
                Ok(_) | Err(_) => {
                    store.preserve_corrupt();
                    index_readable = false;
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(%error, "could not read private screenshot history");
                index_readable = false;
            }
        }
        if store.folder.is_dir() {
            store.clean_staging();
            if index_readable {
                store.sweep_orphans();
            }
        }
        store
    }

    fn index(&self) -> PathBuf {
        self.folder.join(INDEX)
    }

    fn sub(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    fn staging_path(&self, tag: &str) -> PathBuf {
        let sequence = NEXT_STAGING.fetch_add(1, Ordering::Relaxed);
        self.sub(STAGING)
            .join(format!("{}-{sequence}-{tag}.tmp", std::process::id()))
    }

    fn ensure_layout(&self) -> io::Result<()> {
        super::super::create_owner_folder(&self.folder)?;
        for name in [ORIGINALS, PREVIEWS, STAGING, PRESERVED] {
            super::super::create_owner_folder(&self.sub(name))?;
        }
        Ok(())
    }

    /// Stores `draft` unless private history is disabled or the same
    /// `capture_id` is already present in the retention window. A duplicate
    /// returns the existing entry without writing new files.
    pub fn put(
        &mut self,
        draft: ArchiveDraft,
        now_ms: u64,
        retention: ArchiveRetention,
    ) -> io::Result<ArchiveEntry> {
        validate_draft(&draft, self.limits)?;
        self.prune(now_ms, retention)?;
        if let Some(existing) = self
            .entries
            .iter()
            .rev()
            .find(|entry| entry.capture_id == draft.capture_id)
        {
            return Ok(existing.public(&self.folder));
        }

        self.ensure_layout()?;
        let format = draft.format;
        let mut id = self.next_id.max(1);
        while exists_no_follow(&self.folder.join(original_rel(id, format)))
            || exists_no_follow(&self.folder.join(preview_rel(id)))
        {
            id = id.saturating_add(1);
        }

        let folder = self.folder.clone();
        let staging_original = self.staging_path("original");
        let staging_preview = self.staging_path("preview");
        let cleanup_new = || {
            let _ = fs::remove_file(&staging_original);
            let _ = fs::remove_file(&staging_preview);
            let _ = fs::remove_file(folder.join(original_rel(id, format)));
            let _ = fs::remove_file(folder.join(preview_rel(id)));
        };
        if let Err(error) = write_new_owner_file(&staging_original, &draft.original) {
            cleanup_new();
            return Err(error);
        }
        if let Err(error) = write_new_owner_file(&staging_preview, &draft.preview_png) {
            cleanup_new();
            return Err(error);
        }

        let final_original = self.folder.join(original_rel(id, format));
        let final_preview = self.folder.join(preview_rel(id));
        if let Err(error) = fs::rename(&staging_original, &final_original) {
            cleanup_new();
            return Err(error);
        }
        if let Err(error) = fs::rename(&staging_preview, &final_preview) {
            cleanup_new();
            return Err(error);
        }
        let original_identity = match owned_identity(&final_original) {
            Ok(identity) => identity,
            Err(error) => {
                cleanup_new();
                return Err(error);
            }
        };
        let preview_identity = match owned_identity(&final_preview) {
            Ok(identity) => identity,
            Err(error) => {
                cleanup_new();
                return Err(error);
            }
        };

        let entry = PrivateEntry {
            id,
            capture_id: draft.capture_id,
            at_ms: draft.at_ms,
            format,
            ownership: ArchiveOwnership::Private,
            original: original_rel(id, format),
            preview: preview_rel(id),
            original_bytes: draft.original.len() as u64,
            preview_bytes: draft.preview_png.len() as u64,
            original_identity,
            preview_identity,
        };
        let mut next = self.entries.clone();
        next.push(entry.clone());
        next.sort_by_key(|entry| (entry.at_ms, entry.id));
        let (evicted, _, _) = trim_to_limits(&mut next, self.limits, Some(id));
        let prepared = match self.prepare_removals(&evicted) {
            Ok(prepared) => prepared,
            Err(error) => {
                cleanup_new();
                return Err(error);
            }
        };
        let next_id = id.saturating_add(1);
        if let Err(error) = self.persist_entries(&next, next_id) {
            self.restore_removals(prepared);
            cleanup_new();
            return Err(error);
        }
        self.next_id = next_id;
        self.entries = next;
        self.finish_removals(prepared);
        let _ = fs::remove_file(&staging_original);
        let _ = fs::remove_file(&staging_preview);
        super::super::bump_revision();
        Ok(entry.public(&self.folder))
    }

    /// Newest-first private entries inside `retention` whose original and
    /// preview still match the identity this archive wrote.
    pub fn list(&self, now_ms: u64, retention: ArchiveRetention) -> Vec<ArchiveEntry> {
        let max_age = retention.max_age_ms();
        let mut rows: Vec<&PrivateEntry> = self
            .entries
            .iter()
            .filter(|entry| now_ms.saturating_sub(entry.at_ms) < max_age)
            .filter(|entry| {
                self.file_matches(&entry.original, entry.original_identity)
                    && self.file_matches(&entry.preview, entry.preview_identity)
            })
            .collect();
        rows.sort_by_key(|entry| std::cmp::Reverse((entry.at_ms, entry.id)));
        rows.into_iter()
            .map(|entry| entry.public(&self.folder))
            .collect()
    }

    /// Removes expired, invalid, duplicate, and over-limit entries. Media is
    /// deleted only after the new index is atomically published; a file whose
    /// identity changed is moved intact to `preserved/` instead of deleted.
    pub fn prune(
        &mut self,
        now_ms: u64,
        retention: ArchiveRetention,
    ) -> io::Result<ArchivePruneReport> {
        let mut sorted = self.entries.clone();
        sorted.sort_by_key(|entry| (entry.at_ms, entry.id));

        let mut seen = HashSet::new();
        let mut unique_rev = Vec::with_capacity(sorted.len());
        let mut duplicates = Vec::new();
        for entry in sorted.into_iter().rev() {
            if seen.insert(entry.capture_id.clone()) {
                unique_rev.push(entry);
            } else {
                duplicates.push(entry);
            }
        }
        unique_rev.reverse();

        let mut valid = Vec::with_capacity(unique_rev.len());
        let mut invalid = Vec::new();
        for entry in unique_rev {
            if self.entry_matches_disk(&entry)? {
                valid.push(entry);
            } else {
                invalid.push(entry);
            }
        }

        let max_age = retention.max_age_ms();
        let mut fresh = Vec::with_capacity(valid.len());
        let mut expired = Vec::new();
        for entry in valid {
            if now_ms.saturating_sub(entry.at_ms) >= max_age {
                expired.push(entry);
            } else {
                fresh.push(entry);
            }
        }
        let (over, over_count, over_budget) = trim_to_limits(&mut fresh, self.limits, None);
        let report = ArchivePruneReport {
            expired: expired.len(),
            over_count,
            over_budget,
            invalid: invalid.len(),
            duplicates: duplicates.len(),
            remaining: fresh.len(),
            bytes: fresh.iter().map(PrivateEntry::bytes).sum(),
        };

        if invalid.is_empty()
            && expired.is_empty()
            && over.is_empty()
            && duplicates.is_empty()
            && fresh == self.entries
        {
            return Ok(report);
        }
        let mut removed =
            Vec::with_capacity(duplicates.len() + invalid.len() + expired.len() + over.len());
        removed.extend(duplicates);
        removed.extend(invalid);
        removed.extend(expired);
        removed.extend(over);
        if removed.is_empty() {
            self.persist_entries(&fresh, self.next_id)?;
            self.entries = fresh;
            super::super::bump_revision();
            return Ok(report);
        }
        let prepared = self.prepare_removals(&removed)?;
        if let Err(error) = self.persist_entries(&fresh, self.next_id) {
            self.restore_removals(prepared);
            return Err(error);
        }
        self.entries = fresh;
        self.finish_removals(prepared);
        super::super::bump_revision();
        Ok(report)
    }

    /// Identity-checked removal: if either recorded file exists with a
    /// different identity, returns `Changed` and leaves the entry and files
    /// untouched.
    pub fn remove(&mut self, id: u64) -> io::Result<ArchiveRemoval> {
        let Some(position) = self.entries.iter().position(|entry| entry.id == id) else {
            return Ok(ArchiveRemoval::NotFound);
        };
        let entry = self.entries[position].clone();
        let original_path = self.folder.join(&entry.original);
        let preview_path = self.folder.join(&entry.preview);
        let original = inspect_file(&original_path, entry.original_identity)?;
        let preview = inspect_file(&preview_path, entry.preview_identity)?;
        if original == PathInspection::Changed || preview == PathInspection::Changed {
            return Ok(ArchiveRemoval::Changed);
        }
        let mut next = self.entries.clone();
        next.remove(position);
        self.persist_entries(&next, self.next_id)?;
        self.entries = next;
        if original == PathInspection::Matches {
            self.delete_file(&original_path);
        }
        if preview == PathInspection::Matches {
            self.delete_file(&preview_path);
        }
        super::super::bump_revision();
        Ok(ArchiveRemoval::Removed)
    }

    /// Removes every private entry. Files are deleted; changed files are kept
    /// in `preserved/`. Never touches the legacy CaptureStore or exports.
    pub fn clear(&mut self) -> io::Result<usize> {
        let removed = self.entries.len();
        if removed == 0 {
            return Ok(0);
        }
        let prepared = self.prepare_removals(&self.entries)?;
        if let Err(error) = self.persist_entries(&[], self.next_id) {
            self.restore_removals(prepared);
            return Err(error);
        }
        self.entries.clear();
        self.finish_removals(prepared);
        super::super::bump_revision();
        Ok(removed)
    }

    fn entry_matches_disk(&self, entry: &PrivateEntry) -> io::Result<bool> {
        let original = inspect_file(&self.folder.join(&entry.original), entry.original_identity)?;
        let preview = inspect_file(&self.folder.join(&entry.preview), entry.preview_identity)?;
        Ok(original == PathInspection::Matches && preview == PathInspection::Matches)
    }

    fn file_matches(&self, relative: &str, expected: FileIdentity) -> bool {
        matches!(
            inspect_file(&self.folder.join(relative), expected),
            Ok(PathInspection::Matches)
        )
    }

    fn prepare_removals(&self, entries: &[PrivateEntry]) -> io::Result<PreparedRemoval> {
        let mut prepared = PreparedRemoval::default();
        let result = (|| -> io::Result<()> {
            for entry in entries {
                for (relative, expected) in [
                    (&entry.original, entry.original_identity),
                    (&entry.preview, entry.preview_identity),
                ] {
                    let path = self.folder.join(relative);
                    match inspect_file(&path, expected)? {
                        PathInspection::Missing => {}
                        PathInspection::Matches => prepared.delete.push(path),
                        PathInspection::Changed => {
                            let preserved = self.quarantine(&path)?;
                            prepared.moved.push((path, preserved));
                        }
                    }
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.restore_removals(prepared);
            return Err(error);
        }
        Ok(prepared)
    }

    fn finish_removals(&self, prepared: PreparedRemoval) {
        for path in prepared.delete {
            self.delete_file(&path);
        }
    }

    fn restore_removals(&self, prepared: PreparedRemoval) {
        for (original, preserved) in prepared.moved.into_iter().rev() {
            let _ = fs::rename(&preserved, &original);
        }
    }

    fn delete_file(&self, path: &Path) {
        if let Err(error) = fs::remove_file(path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "could not remove private screenshot file");
        }
    }

    fn quarantine(&self, path: &Path) -> io::Result<PathBuf> {
        let directory = self.sub(PRESERVED);
        super::super::create_owner_folder(&directory)?;
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "file has no name"))?;
        let mut destination = directory.join(name);
        let mut attempt = 1u32;
        while exists_no_follow(&destination) {
            let mut unique = name.to_os_string();
            unique.push(format!("-{attempt}"));
            destination = directory.join(unique);
            attempt = attempt.saturating_add(1);
            if attempt == u32::MAX {
                return Err(io::Error::other("too many preserved private files"));
            }
        }
        fs::rename(path, &destination)?;
        Ok(destination)
    }

    fn persist_entries(&self, entries: &[PrivateEntry], next_id: u64) -> io::Result<()> {
        self.ensure_layout()?;
        let saved = Saved {
            version: VERSION,
            next_id,
            entries: entries.to_vec(),
        };
        let json = serde_json::to_vec(&saved).map_err(io::Error::other)?;
        let temporary = self.staging_path("index");
        if let Err(error) = write_new_owner_file(&temporary, &json) {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        if let Err(error) = fs::rename(&temporary, self.index()) {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        Ok(())
    }

    fn clean_staging(&self) {
        let directory = self.sub(STAGING);
        let Ok(entries) = fs::read_dir(&directory) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_file() {
                let _ = fs::remove_file(&path);
            }
        }
    }

    fn sweep_orphans(&self) {
        let mut referenced = HashSet::new();
        for entry in &self.entries {
            referenced.insert(entry.original.clone());
            referenced.insert(entry.preview.clone());
        }
        for (name, prefix) in [(ORIGINALS, ORIGINALS), (PREVIEWS, PREVIEWS)] {
            let directory = self.sub(name);
            let Ok(entries) = fs::read_dir(&directory) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if !meta.file_type().is_file() {
                    continue;
                }
                let Some(file_name) = path.file_name() else {
                    continue;
                };
                let relative = format!("{prefix}/{}", file_name.to_string_lossy());
                if !referenced.contains(&relative) {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }

    fn preserve_corrupt(&self) {
        let backup = self.folder.join("index.json.corrupt");
        if let Err(error) = fs::rename(self.index(), &backup) {
            tracing::warn!(%error, "could not preserve malformed private screenshot history");
        }
    }
}

fn original_rel(id: u64, format: ArchiveFormat) -> String {
    format!("{ORIGINALS}/{id}.{}", format.extension())
}

fn preview_rel(id: u64) -> String {
    format!("{PREVIEWS}/{id}.png")
}

fn valid_saved_entry(entry: &PrivateEntry) -> bool {
    entry.id >= 1
        && entry.ownership == ArchiveOwnership::Private
        && !entry.capture_id.trim().is_empty()
        && entry.capture_id.len() <= MAX_CAPTURE_ID_BYTES
        && entry.original == original_rel(entry.id, entry.format)
        && entry.preview == preview_rel(entry.id)
        && entry.original_bytes > 0
        && entry.original_bytes <= MAX_ORIGINAL_BYTES as u64
        && entry.preview_bytes > 0
        && entry.preview_bytes <= MAX_PREVIEW_BYTES as u64
        && entry.original_bytes == entry.original_identity.len
        && entry.preview_bytes == entry.preview_identity.len
}

fn validate_draft(draft: &ArchiveDraft, limits: ArchiveLimits) -> io::Result<()> {
    let invalid = |message: &'static str| Err(io::Error::new(io::ErrorKind::InvalidInput, message));
    if draft.capture_id.trim().is_empty() || draft.capture_id.len() > MAX_CAPTURE_ID_BYTES {
        return invalid("private screenshot needs a stable capture id");
    }
    if draft.original.is_empty() || draft.original.len() > MAX_ORIGINAL_BYTES {
        return invalid("private screenshot original is empty or too large");
    }
    if draft.preview_png.is_empty() || draft.preview_png.len() > MAX_PREVIEW_BYTES {
        return invalid("private screenshot preview is empty or too large");
    }
    if limits.max_entries == 0 {
        return invalid("private screenshot history has no entry capacity");
    }
    let media = (draft.original.len() as u64).saturating_add(draft.preview_png.len() as u64);
    if media > limits.max_bytes {
        return invalid("private screenshot exceeds the history byte budget");
    }
    Ok(())
}

/// Remove oldest entries (never `protected`) until count and byte caps fit.
fn trim_to_limits(
    entries: &mut Vec<PrivateEntry>,
    limits: ArchiveLimits,
    protected: Option<u64>,
) -> (Vec<PrivateEntry>, usize, usize) {
    let mut removed = Vec::new();
    let mut over_count = 0;
    let mut over_budget = 0;
    while entries.len() > limits.max_entries {
        let Some(position) = entries.iter().position(|entry| Some(entry.id) != protected) else {
            break;
        };
        removed.push(entries.remove(position));
        over_count += 1;
    }
    let mut bytes: u64 = entries.iter().map(PrivateEntry::bytes).sum();
    while bytes > limits.max_bytes {
        let Some(position) = entries.iter().position(|entry| Some(entry.id) != protected) else {
            break;
        };
        let gone = entries.remove(position);
        bytes = bytes.saturating_sub(gone.bytes());
        removed.push(gone);
        over_budget += 1;
    }
    (removed, over_count, over_budget)
}

fn exists_no_follow(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn inspect_file(path: &Path, expected: FileIdentity) -> io::Result<PathInspection> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(PathInspection::Missing),
        Err(error) => Err(error),
        Ok(meta) if meta.file_type().is_file() && file_identity(&meta) == expected => {
            Ok(PathInspection::Matches)
        }
        Ok(_) => Ok(PathInspection::Changed),
    }
}

fn owned_identity(path: &Path) -> io::Result<FileIdentity> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "private screenshot is not a regular file",
        ));
    }
    Ok(file_identity(&meta))
}

fn file_identity(meta: &fs::Metadata) -> FileIdentity {
    let nanos = |time: io::Result<SystemTime>| -> u64 {
        time.ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .and_then(|age| u64::try_from(age.as_nanos()).ok())
            .unwrap_or(0)
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        FileIdentity {
            len: meta.len(),
            modified_ns: nanos(meta.modified()),
            created_ns: nanos(meta.created()),
            dev: meta.dev(),
            ino: meta.ino(),
            changed_ns: if meta.ctime() >= 0 {
                (meta.ctime() as u64)
                    .saturating_mul(1_000_000_000)
                    .saturating_add(meta.ctime_nsec().max(0) as u64)
            } else {
                0
            },
        }
    }
    #[cfg(not(unix))]
    {
        FileIdentity {
            len: meta.len(),
            modified_ns: nanos(meta.modified()),
            created_ns: nanos(meta.created()),
            ..FileIdentity::default()
        }
    }
}

fn write_new_owner_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    super::super::super::restrict_to_owner(&file)?;
    file.write_all(bytes)?;
    file.sync_all()
}
