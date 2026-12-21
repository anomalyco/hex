//! Owner-only private recording-source copies tied to the opt-in capture
//! history policy. The still-image archive index and UI stay untouched.
//!
//! Holds raw audio (microphone/system) and visual (clean video, camera,
//! sanitized effects) source files with their signed movie-relative offsets
//! while history retains them. Removal, expiry, clearing, and turning history
//! off delete only these private copies; user exports are untouched. An open
//! reader lease defers deletion until the editor/export releases it.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::{ARCHIVE_MAX_BYTES, ARCHIVE_MAX_ENTRIES, ArchiveLimits, ArchiveRetention};

mod storage;

use storage::{
    EntryDisk, entry_dir_id, exists_no_follow, inspect_entry_dir, preflight_draft,
    quarantine_entry, read_entry_manifest, remove_entry_dir, stage_entry, trim_to_limits,
    valid_entry, validate_draft, write_new_owner_file,
};

/// Independent recording-source hard budget reusing the parent private
/// history limits without sharing still-image archive counters.
const DEFAULT_RECORDING_LIMITS: ArchiveLimits = ArchiveLimits {
    max_entries: ARCHIVE_MAX_ENTRIES,
    max_bytes: ARCHIVE_MAX_BYTES,
};

const VERSION: u32 = 1;
const FOLDER: &str = "recording-sources";
const INDEX: &str = "index.json";
const STAGING: &str = "staging";
const ENTRIES: &str = "entries";
const PRESERVED: &str = "preserved";
const ENTRY_MANIFEST: &str = "entry.json";
const MAX_CAPTURE_ID_BYTES: usize = 256;
const MAX_FILES: usize = 16;
const MAX_INDEX_BYTES: u64 = 8 * 1024 * 1024;

type LeaseKey = (PathBuf, u64);
type LeaseMap = HashMap<LeaseKey, Weak<RecordingLeaseState>>;
type LeaseRegistry = Mutex<LeaseMap>;
type DurableHistories = HashMap<String, PathBuf>;
static NEXT_STAGING: AtomicU64 = AtomicU64::new(0);
static LEASES: OnceLock<LeaseRegistry> = OnceLock::new();

/// Stable identity of a regular movie/source file, matching the capture
/// artifact's dev/inode/len/ctime identity on Unix.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub(crate) struct RecordingIdentity {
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

impl RecordingIdentity {
    pub(crate) fn read(path: &Path) -> Option<Self> {
        let meta = fs::symlink_metadata(path).ok()?;
        if !meta.file_type().is_file() {
            return None;
        }
        Some(Self::from_meta(&meta))
    }

    fn from_meta(meta: &fs::Metadata) -> Self {
        let nanos = |time: io::Result<SystemTime>| -> u64 {
            time.ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .and_then(|age| u64::try_from(age.as_nanos()).ok())
                .unwrap_or(0)
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Self {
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
            Self {
                len: meta.len(),
                modified_ns: nanos(meta.modified()),
                created_ns: nanos(meta.created()),
                ..Self::default()
            }
        }
    }
}

/// Which raw audio or visual source a stored file holds.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RecordingSourceKind {
    Mic,
    System,
    Clean,
    Camera,
    Effects,
}

impl RecordingSourceKind {
    pub(crate) const MAX_FILES_PER_ENTRY: usize = MAX_FILES;

    fn stem(self) -> &'static str {
        match self {
            Self::Mic => "mic",
            Self::System => "system",
            Self::Clean => "clean",
            Self::Camera => "camera",
            Self::Effects => "effects",
        }
    }

    fn default_extension(self) -> &'static str {
        match self {
            Self::Mic => "wav",
            Self::System => "m4a",
            Self::Clean => "mp4",
            Self::Camera => "mov",
            Self::Effects => "json",
        }
    }

    fn is_singleton(self) -> bool {
        matches!(self, Self::Clean | Self::Camera | Self::Effects)
    }

    fn valid_offset(self, offset_ms: i64) -> bool {
        match self {
            Self::Clean | Self::Effects => offset_ms == 0,
            Self::Mic | Self::System | Self::Camera => true,
        }
    }
}

/// A source file to copy into private retention.
pub(crate) struct RecordingSourceInput {
    pub(crate) path: PathBuf,
    pub(crate) kind: RecordingSourceKind,
    pub(crate) offset_ms: i64,
}

/// A recording's private source retention request. `history_key` links it to
/// the durable legacy capture-history row that owns its retention lifetime.
pub(crate) struct RecordingSourceDraft {
    pub(crate) capture_id: String,
    pub(crate) history_key: String,
    pub(crate) at_ms: u64,
    pub(crate) movie: RecordingIdentity,
    pub(crate) files: Vec<RecordingSourceInput>,
}

/// One source file owned by the private archive.
pub(crate) struct RecordingOpenedSource {
    pub(crate) path: PathBuf,
    pub(crate) kind: RecordingSourceKind,
    pub(crate) offset_ms: i64,
}

/// An opened recording-source copy plus a lease that keeps its files alive
/// while the editor or an export holds it, even if history removes the row.
pub(crate) struct RecordingSourceAccess {
    pub(crate) files: Vec<RecordingOpenedSource>,
    pub(crate) lease: RecordingSourceLease,
}

pub(crate) struct RecordingLeaseState {
    folder: PathBuf,
    id: u64,
    dir: PathBuf,
    files: Vec<StoredFile>,
    released: AtomicBool,
}

impl Drop for RecordingLeaseState {
    fn drop(&mut self) {
        if self.released.load(Ordering::Acquire) {
            remove_entry_dir(&self.folder, self.id, &self.dir, &self.files);
        }
    }
}

/// Cloneable claim on retained recording sources. Dropping an unreleased
/// lease leaves archive ownership in place; after archive removal releases it,
/// the last clone deletes the private directory.
pub(crate) type RecordingSourceLease = Arc<RecordingLeaseState>;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct StoredFile {
    name: String,
    kind: RecordingSourceKind,
    offset_ms: i64,
    bytes: u64,
    identity: RecordingIdentity,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct RecordingEntry {
    id: u64,
    capture_id: String,
    #[serde(default)]
    history_key: String,
    at_ms: u64,
    movie: RecordingIdentity,
    files: Vec<StoredFile>,
}

#[derive(Deserialize, Serialize)]
struct Saved {
    version: u32,
    next_id: u64,
    entries: Vec<RecordingEntry>,
}

/// Owner-only store for private recording-source copies.
#[derive(Debug)]
pub(crate) struct RecordingSourceStore {
    folder: PathBuf,
    next_id: u64,
    entries: Vec<RecordingEntry>,
    limits: ArchiveLimits,
}

impl RecordingSourceStore {
    pub(crate) fn open(folder: PathBuf) -> Self {
        Self::open_with_limits(folder, DEFAULT_RECORDING_LIMITS)
    }

    pub(crate) fn open_with_limits(folder: PathBuf, limits: ArchiveLimits) -> Self {
        let mut store = Self {
            folder,
            next_id: 1,
            entries: Vec::new(),
            limits,
        };
        let index = store.index();
        let too_big = fs::metadata(&index).is_ok_and(|meta| meta.len() > MAX_INDEX_BYTES);
        let mut index_missing = false;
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
                        if valid_entry(&entry) {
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
            Err(error) if error.kind() == io::ErrorKind::NotFound => index_missing = true,
            Err(error) => {
                tracing::warn!(%error, "could not read private recording sources");
                index_readable = false;
            }
        }
        if !store.root().is_dir() {
            return store;
        }
        store.clean_staging();
        if !index_readable || index_missing {
            let recovered = store.recover_entries();
            if !recovered.is_empty() {
                let next_id = recovered.iter().fold(store.next_id.max(1), |next, entry| {
                    next.max(entry.id.saturating_add(1))
                });
                store.entries = recovered;
                store.next_id = next_id;
                if let Err(error) = store.persist_entries(&store.entries, store.next_id) {
                    tracing::warn!(%error, "could not rebuild private recording-source index");
                }
            }
        }
        store.sweep_orphans();
        store
    }

    fn root(&self) -> PathBuf {
        self.folder.join(FOLDER)
    }

    fn index(&self) -> PathBuf {
        self.root().join(INDEX)
    }

    fn entries_dir(&self) -> PathBuf {
        self.root().join(ENTRIES)
    }

    fn entry_dir(&self, id: u64) -> PathBuf {
        self.entries_dir().join(id.to_string())
    }

    fn staging_dir(&self) -> PathBuf {
        self.root().join(STAGING)
    }

    fn preserved_dir(&self) -> PathBuf {
        self.root().join(PRESERVED)
    }

    fn ensure_layout(&self) -> io::Result<()> {
        super::super::create_owner_folder(&self.root())?;
        for directory in [self.entries_dir(), self.staging_dir(), self.preserved_dir()] {
            super::super::create_owner_folder(&directory)?;
        }
        Ok(())
    }

    /// Copies `draft` into owner-only storage, deduplicating by `capture_id`.
    /// Returns a lease on the stored source files.
    pub(crate) fn put(
        &mut self,
        draft: RecordingSourceDraft,
        now_ms: u64,
        retention: ArchiveRetention,
    ) -> io::Result<RecordingSourceAccess> {
        validate_draft(&draft)?;
        if self.limits.max_entries == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "private recording sources have no entry capacity",
            ));
        }
        preflight_draft(&draft, self.limits.max_bytes)?;
        self.prune(now_ms, retention)?;
        if let Some(existing) = self
            .entries
            .iter()
            .rev()
            .find(|entry| entry.capture_id == draft.capture_id)
            .cloned()
        {
            return self.access_for(&existing);
        }

        self.ensure_layout()?;
        let mut id = self.next_id.max(1);
        while exists_no_follow(&self.entry_dir(id)) {
            id = id.saturating_add(1);
        }
        let sequence = NEXT_STAGING.fetch_add(1, Ordering::Relaxed);
        let staging = self
            .staging_dir()
            .join(format!("{}-{id}-{sequence}.tmp", std::process::id()));
        let entry = match stage_entry(&staging, id, &draft, self.limits.max_bytes) {
            Ok(entry) => entry,
            Err(error) => {
                let _ = fs::remove_dir_all(&staging);
                return Err(error);
            }
        };
        let final_dir = self.entry_dir(id);
        if exists_no_follow(&final_dir) {
            let _ = fs::remove_dir_all(&staging);
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "private recording-source entry already exists",
            ));
        }
        if let Err(error) = fs::rename(&staging, &final_dir) {
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }

        let mut next = self.entries.clone();
        next.push(entry.clone());
        next.sort_by_key(|entry| (entry.at_ms, entry.id));
        let evicted = trim_to_limits(&mut next, self.limits, Some(id));
        let next_id = id.saturating_add(1);
        if let Err(error) = self.persist_entries(&next, next_id) {
            remove_entry_dir(&self.folder, id, &final_dir, &entry.files);
            return Err(error);
        }
        self.next_id = next_id;
        self.entries = next;
        for entry in &evicted {
            release_entry(&self.folder, entry);
        }
        super::super::bump_revision();
        self.access_for(&entry)
    }

    /// Removes expired, invalid, or no longer movie-matching entries.
    pub(crate) fn prune(&mut self, now_ms: u64, retention: ArchiveRetention) -> io::Result<usize> {
        self.retain(now_ms, retention, None)
    }

    /// Reconciles entries with durable legacy rows and each row's current
    /// movie identity, then applies expiry and disk validation. The durable
    /// snapshot is passed in so callers never acquire the capture-history lock
    /// while holding this store lock.
    pub(crate) fn reconcile(
        &mut self,
        now_ms: u64,
        retention: ArchiveRetention,
        histories: &DurableHistories,
    ) -> io::Result<usize> {
        self.retain(now_ms, retention, Some(histories))
    }

    fn retain(
        &mut self,
        now_ms: u64,
        retention: ArchiveRetention,
        histories: Option<&DurableHistories>,
    ) -> io::Result<usize> {
        let max_age = retention.max_age_ms();
        let mut keep = Vec::new();
        let mut removed = Vec::new();
        for entry in self.entries.clone() {
            let expired = now_ms.saturating_sub(entry.at_ms) >= max_age;
            let linked = histories.is_none_or(|histories| {
                histories
                    .get(&entry.history_key)
                    .is_some_and(|movie| RecordingIdentity::read(movie) == Some(entry.movie))
            });
            if expired || !linked || !self.entry_matches_disk(&entry)? {
                removed.push(entry);
            } else {
                keep.push(entry);
            }
        }
        keep.sort_by_key(|entry| (entry.at_ms, entry.id));
        removed.extend(trim_to_limits(&mut keep, self.limits, None));
        if removed.is_empty() {
            return Ok(0);
        }
        if let Err(error) = self.persist_entries(&keep, self.next_id) {
            tracing::warn!(%error, "could not update private recording-source index");
        }
        self.entries = keep;
        for entry in &removed {
            release_entry(&self.folder, entry);
        }
        super::super::bump_revision();
        Ok(removed.len())
    }

    /// Removes every private recording-source entry, including those recovered
    /// from a corrupt/unreadable index, deferring files still held by a lease.
    pub(crate) fn clear_all(&mut self) -> io::Result<usize> {
        let mut entries = std::mem::take(&mut self.entries);
        let mut seen: HashSet<u64> = entries.iter().map(|entry| entry.id).collect();
        let mut untracked = Vec::new();
        if let Ok(children) = fs::read_dir(self.entries_dir()) {
            for child in children.flatten() {
                let path = child.path();
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if !meta.file_type().is_dir() {
                    continue;
                }
                let Some(id) = entry_dir_id(&path) else {
                    continue;
                };
                if seen.contains(&id) {
                    continue;
                }
                if let Some(entry) = read_entry_manifest(&path, id) {
                    seen.insert(id);
                    entries.push(entry);
                } else {
                    untracked.push((id, path));
                }
            }
        }
        if entries.is_empty() && untracked.is_empty() {
            return Ok(0);
        }
        if !entries.is_empty()
            && let Err(error) = self.persist_entries(&[], self.next_id)
        {
            tracing::warn!(%error, "could not update private recording-source index after clear");
        }
        let removed = entries.len();
        for entry in &entries {
            release_entry(&self.folder, entry);
        }
        for (id, path) in untracked {
            if lease_active(&self.folder, id) {
                continue;
            }
            if let Err(error) = quarantine_entry(&self.folder, id, &path) {
                tracing::warn!(%error, "could not quarantine untracked private recording sources");
            }
        }
        super::super::bump_revision();
        Ok(removed)
    }

    /// Removes every private recording-source entry linked to the durable
    /// legacy capture-history key.
    pub(crate) fn remove_by_history_key(&mut self, history_key: &str) -> io::Result<usize> {
        let removed: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| entry.history_key == history_key)
            .cloned()
            .collect();
        if removed.is_empty() {
            return Ok(0);
        }
        let next: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| entry.history_key != history_key)
            .cloned()
            .collect();
        if let Err(error) = self.persist_entries(&next, self.next_id) {
            tracing::warn!(%error, "could not update private recording-source index");
        }
        self.entries = next;
        for entry in &removed {
            release_entry(&self.folder, entry);
        }
        super::super::bump_revision();
        Ok(removed.len())
    }

    /// Finds the newest valid entry whose movie still has `movie`'s stable
    /// identity and opens it with a lease.
    pub(crate) fn open_by_identity(
        &self,
        movie: RecordingIdentity,
    ) -> io::Result<Option<RecordingSourceAccess>> {
        let mut found = None;
        for entry in self.entries.iter().rev() {
            if entry.movie == movie && self.entry_matches_disk(entry)? {
                found = Some(entry);
                break;
            }
        }
        let Some(entry) = found else {
            return Ok(None);
        };
        self.access_for(entry).map(Some)
    }

    fn access_for(&self, entry: &RecordingEntry) -> io::Result<RecordingSourceAccess> {
        if !self.entry_matches_disk(entry)? {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "private recording sources are unavailable",
            ));
        }
        let directory = self.entry_dir(entry.id);
        let files = entry
            .files
            .iter()
            .map(|file| RecordingOpenedSource {
                path: directory.join(&file.name),
                kind: file.kind,
                offset_ms: file.offset_ms,
            })
            .collect();
        Ok(RecordingSourceAccess {
            files,
            lease: lease_for(&self.folder, entry),
        })
    }

    fn entry_matches_disk(&self, entry: &RecordingEntry) -> io::Result<bool> {
        Ok(matches!(
            inspect_entry_dir(&self.entry_dir(entry.id), &entry.files)?,
            EntryDisk::Complete
        ))
    }

    fn recover_entries(&self) -> Vec<RecordingEntry> {
        let mut recovered = Vec::new();
        let Ok(children) = fs::read_dir(self.entries_dir()) else {
            return recovered;
        };
        for child in children.flatten() {
            let path = child.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.file_type().is_dir() {
                continue;
            }
            let Some(id) = entry_dir_id(&path) else {
                continue;
            };
            if let Some(entry) = read_entry_manifest(&path, id) {
                recovered.push(entry);
            }
        }
        recovered.sort_by_key(|entry| (entry.at_ms, entry.id));
        recovered
    }

    fn persist_entries(&self, entries: &[RecordingEntry], next_id: u64) -> io::Result<()> {
        self.ensure_layout()?;
        let saved = Saved {
            version: VERSION,
            next_id,
            entries: entries.to_vec(),
        };
        let json = serde_json::to_vec(&saved).map_err(io::Error::other)?;
        let sequence = NEXT_STAGING.fetch_add(1, Ordering::Relaxed);
        let temporary = self
            .staging_dir()
            .join(format!("index-{}-{sequence}.tmp", std::process::id()));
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
        let Ok(entries) = fs::read_dir(self.staging_dir()) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.file_type().is_dir() {
                let _ = fs::remove_dir_all(&path);
            } else {
                let _ = fs::remove_file(&path);
            }
        }
    }

    fn sweep_orphans(&self) {
        let referenced: HashSet<u64> = self.entries.iter().map(|entry| entry.id).collect();
        let Ok(children) = fs::read_dir(self.entries_dir()) else {
            return;
        };
        for child in children.flatten() {
            let path = child.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.file_type().is_dir() {
                continue;
            }
            let Some(id) = entry_dir_id(&path) else {
                continue;
            };
            if referenced.contains(&id) {
                continue;
            }
            if let Some(entry) = read_entry_manifest(&path, id) {
                release_entry(&self.folder, &entry);
            } else if !lease_active(&self.folder, id)
                && let Err(error) = quarantine_entry(&self.folder, id, &path)
            {
                tracing::warn!(%error, "could not quarantine untracked private recording sources");
            }
        }
    }

    fn preserve_corrupt(&self) {
        let backup = self.root().join("index.json.corrupt");
        if let Err(error) = fs::rename(self.index(), &backup) {
            tracing::warn!(%error, "could not preserve malformed private recording sources");
        }
    }
}

fn leases() -> &'static LeaseRegistry {
    LEASES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lease_active(folder: &Path, id: u64) -> bool {
    leases()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&(folder.to_path_buf(), id))
        .is_some_and(|weak| weak.upgrade().is_some())
}

fn lease_for(folder: &Path, entry: &RecordingEntry) -> RecordingSourceLease {
    let key = (folder.to_path_buf(), entry.id);
    let mut leases = leases().lock().unwrap_or_else(|error| error.into_inner());
    if let Some(state) = leases.get(&key).and_then(Weak::upgrade) {
        return state;
    }
    leases.retain(|_, weak| weak.upgrade().is_some());
    let state = Arc::new(RecordingLeaseState {
        folder: folder.to_path_buf(),
        id: entry.id,
        dir: folder.join(FOLDER).join(ENTRIES).join(entry.id.to_string()),
        files: entry.files.clone(),
        released: AtomicBool::new(false),
    });
    leases.insert(key, Arc::downgrade(&state));
    state
}

fn release_entry(folder: &Path, entry: &RecordingEntry) {
    let key = (folder.to_path_buf(), entry.id);
    let held = {
        let mut leases = leases().lock().unwrap_or_else(|error| error.into_inner());
        leases.remove(&key).and_then(|weak| weak.upgrade())
    };
    if let Some(state) = held {
        state.released.store(true, Ordering::Release);
        drop(state);
        return;
    }
    let dir = folder.join(FOLDER).join(ENTRIES).join(entry.id.to_string());
    remove_entry_dir(folder, entry.id, &dir, &entry.files);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 60 * 60 * 1_000;
    const DRAFT_BYTES: u64 = b"mic-bytes".len() as u64 + b"system-bytes".len() as u64;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "hex-private-recording-sources-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn draft(root: &Path, id: &str, at_ms: u64) -> RecordingSourceDraft {
        let movie = root.join(format!("{id}.mp4"));
        fs::write(&movie, b"movie").unwrap();
        let mic = root.join(format!("{id}-mic.wav"));
        fs::write(&mic, b"mic-bytes").unwrap();
        let system = root.join(format!("{id}-system.m4a"));
        fs::write(&system, b"system-bytes").unwrap();
        RecordingSourceDraft {
            capture_id: id.into(),
            history_key: format!("legacy-{id}"),
            at_ms,
            movie: RecordingIdentity::read(&movie).unwrap(),
            files: vec![
                RecordingSourceInput {
                    path: mic,
                    kind: RecordingSourceKind::Mic,
                    offset_ms: -120,
                },
                RecordingSourceInput {
                    path: system,
                    kind: RecordingSourceKind::System,
                    offset_ms: 35,
                },
            ],
        }
    }

    #[test]
    fn recording_sources_are_owner_only_and_reopen_by_movie_identity() {
        let root = folder("reopen");
        let private = root.join("private");
        let draft = draft(&root, "rec-one", DAY);
        let movie = draft.movie;
        let mut store = RecordingSourceStore::open(private.clone());
        let access = store.put(draft, DAY, ArchiveRetention::Week).unwrap();
        assert_eq!(access.files.len(), 2);
        assert_eq!(access.files[0].kind, RecordingSourceKind::Mic);
        assert_eq!(access.files[0].offset_ms, -120);
        assert_eq!(access.files[1].kind, RecordingSourceKind::System);
        assert_eq!(access.files[1].offset_ms, 35);
        assert_eq!(fs::read(&access.files[0].path).unwrap(), b"mic-bytes");
        assert_eq!(fs::read(&access.files[1].path).unwrap(), b"system-bytes");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&private.join(FOLDER)), 0o700);
            assert_eq!(mode(&access.files[0].path), 0o600);
            assert_eq!(mode(&access.files[1].path), 0o600);
        }
        drop(access);
        drop(store);
        let store = RecordingSourceStore::open(private);
        let reopened = store.open_by_identity(movie).unwrap().unwrap();
        assert!(reopened.files.iter().all(|file| file.path.is_file()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn retention_remove_and_clear_clean_only_private_copies() {
        let root = folder("lifecycle");
        let private = root.join("private");
        let mut store = RecordingSourceStore::open(private.clone());
        let first = draft(&root, "rec-old", DAY);
        let first_movie = root.join("rec-old.mp4");
        let first_sources: Vec<_> = first.files.iter().map(|file| file.path.clone()).collect();
        let first_access = store.put(first, DAY, ArchiveRetention::Week).unwrap();
        let first_files: Vec<_> = first_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(first_access);
        let second = draft(&root, "rec-new", 2 * DAY);
        let second_access = store.put(second, 2 * DAY, ArchiveRetention::Week).unwrap();
        let second_files: Vec<_> = second_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(second_access);

        assert_eq!(store.prune(8 * DAY, ArchiveRetention::Week).unwrap(), 1);
        assert!(first_files.iter().all(|file| !file.exists()));
        assert!(second_files.iter().all(|file| file.exists()));
        assert!(first_movie.is_file());
        assert!(first_sources.iter().all(|file| file.is_file()));
        assert_eq!(store.remove_by_history_key("legacy-rec-new").unwrap(), 1);
        assert!(second_files.iter().all(|file| !file.exists()));
        assert!(root.join("rec-new.mp4").is_file());
        let third = draft(&root, "rec-third", 9 * DAY);
        let third_access = store.put(third, 9 * DAY, ArchiveRetention::Week).unwrap();
        let third_files: Vec<_> = third_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(third_access);
        assert_eq!(store.clear_all().unwrap(), 1);
        assert!(third_files.iter().all(|file| !file.exists()));
        assert!(root.join("rec-third.mp4").is_file());
        let last_movie = RecordingIdentity::read(&root.join("rec-third.mp4")).unwrap();
        assert!(store.open_by_identity(last_movie).unwrap().is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn removal_defers_private_file_delete_until_the_open_lease_drops() {
        let root = folder("lease");
        let private = root.join("private");
        let mut store = RecordingSourceStore::open(private);
        let draft = draft(&root, "rec-held", DAY);
        let movie = draft.movie;
        let access = store.put(draft, DAY, ArchiveRetention::Week).unwrap();
        let files: Vec<_> = access.files.iter().map(|file| file.path.clone()).collect();
        assert!(files.iter().all(|file| file.is_file()));
        assert_eq!(store.remove_by_history_key("legacy-rec-held").unwrap(), 1);
        assert!(store.open_by_identity(movie).unwrap().is_none());
        assert!(
            files.iter().all(|file| file.is_file()),
            "open lease keeps sources readable"
        );
        drop(access);
        assert!(
            files.iter().all(|file| !file.exists()),
            "last lease drops deferred sources"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn reconcile_removes_dangling_history_and_changed_movie_identity() {
        let root = folder("reconcile");
        let private = root.join("private");
        let mut store = RecordingSourceStore::open(private.clone());
        let keep = draft(&root, "rec-keep", DAY);
        let keep_movie = keep.movie;
        let keep_access = store.put(keep, DAY, ArchiveRetention::Week).unwrap();
        let keep_sources: Vec<_> = keep_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(keep_access);
        let orphan = draft(&root, "rec-orphan", DAY);
        let orphan_access = store.put(orphan, DAY, ArchiveRetention::Week).unwrap();
        let orphan_sources: Vec<_> = orphan_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(orphan_access);
        let replaced = draft(&root, "rec-replaced", DAY);
        let replaced_access = store.put(replaced, DAY, ArchiveRetention::Week).unwrap();
        let replaced_sources: Vec<_> = replaced_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(replaced_access);
        let replaced_movie = root.join("rec-replaced.mp4");
        fs::write(&replaced_movie, b"replaced movie bytes").unwrap();
        let deleted = draft(&root, "rec-deleted", DAY);
        let deleted_access = store.put(deleted, DAY, ArchiveRetention::Week).unwrap();
        let deleted_sources: Vec<_> = deleted_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(deleted_access);
        let deleted_movie = root.join("rec-deleted.mp4");
        fs::remove_file(&deleted_movie).unwrap();

        let histories = HashMap::from([
            ("legacy-rec-keep".to_owned(), root.join("rec-keep.mp4")),
            ("legacy-rec-replaced".to_owned(), replaced_movie.clone()),
            ("legacy-rec-deleted".to_owned(), deleted_movie.clone()),
        ]);
        assert_eq!(
            store
                .reconcile(DAY, ArchiveRetention::Week, &histories)
                .unwrap(),
            3
        );
        assert!(keep_sources.iter().all(|file| file.is_file()));
        assert!(orphan_sources.iter().all(|file| !file.exists()));
        assert!(replaced_sources.iter().all(|file| !file.exists()));
        assert!(deleted_sources.iter().all(|file| !file.exists()));
        assert!(root.join("rec-keep.mp4").is_file());
        assert!(root.join("rec-orphan.mp4").is_file());
        assert!(replaced_movie.is_file());
        assert!(root.join("rec-orphan-mic.wav").is_file());
        assert!(root.join("rec-replaced-mic.wav").is_file());
        assert!(store.open_by_identity(keep_movie).unwrap().is_some());
        assert!(
            store
                .open_by_identity(RecordingIdentity::read(&replaced_movie).unwrap())
                .unwrap()
                .is_none()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn corrupt_index_recovers_entries_and_retention_still_bounds_them() {
        let root = folder("corrupt-recover");
        let private = root.join("private");
        let mut store = RecordingSourceStore::open(private.clone());
        let first = draft(&root, "rec-corrupt", DAY);
        let movie = first.movie;
        let movie_path = root.join("rec-corrupt.mp4");
        let first_access = store.put(first, DAY, ArchiveRetention::Week).unwrap();
        let sources: Vec<_> = first_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(first_access);
        drop(store);
        let index = private.join(FOLDER).join(INDEX);
        fs::write(&index, b"{not json").unwrap();

        let mut reopened = RecordingSourceStore::open(private.clone());
        assert!(private.join(FOLDER).join("index.json.corrupt").exists());
        let access = reopened.open_by_identity(movie).unwrap().unwrap();
        assert_eq!(access.files.len(), 2);
        assert!(
            access
                .files
                .iter()
                .all(|file| sources.iter().any(|source| source == &file.path))
        );
        drop(access);

        let histories = HashMap::from([("legacy-rec-corrupt".to_owned(), movie_path.clone())]);
        assert_eq!(
            reopened
                .reconcile(8 * DAY, ArchiveRetention::Week, &histories)
                .unwrap(),
            1
        );
        assert!(sources.iter().all(|file| !file.exists()));
        assert!(movie_path.is_file(), "user export is untouched");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn explicit_clear_removes_owned_entries_even_with_unreadable_index() {
        let root = folder("unreadable-clear");
        let private = root.join("private");
        let mut store = RecordingSourceStore::open(private.clone());
        let draft = draft(&root, "rec-unreadable", DAY);
        let movie_path = root.join("rec-unreadable.mp4");
        let access = store.put(draft, DAY, ArchiveRetention::Week).unwrap();
        let sources: Vec<_> = access.files.iter().map(|file| file.path.clone()).collect();
        drop(access);
        drop(store);
        let index = private.join(FOLDER).join(INDEX);
        fs::remove_file(&index).unwrap();
        fs::create_dir(&index).unwrap();

        let mut reopened = RecordingSourceStore::open(private.clone());
        assert_eq!(reopened.clear_all().unwrap(), 1);
        assert!(sources.iter().all(|file| !file.exists()));
        assert!(movie_path.is_file(), "user export is untouched");
        assert!(root.join("rec-unreadable-mic.wav").is_file());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn failed_quarantine_keeps_changed_sources_on_clear_and_reopen() {
        let root = folder("quarantine-fail");
        let private = root.join("private");
        let mut store = RecordingSourceStore::open(private.clone());
        let draft = draft(&root, "rec-changed-quarantine", DAY);
        let movie_path = root.join("rec-changed-quarantine.mp4");
        let access = store.put(draft, DAY, ArchiveRetention::Week).unwrap();
        let changed = access.files[0].path.clone();
        let private_entries = private.join(FOLDER).join(ENTRIES);
        drop(access);
        fs::write(&changed, b"changed private source bytes").unwrap();
        let preserved = private.join(FOLDER).join(PRESERVED);
        fs::remove_dir(&preserved).unwrap();
        fs::write(&preserved, b"blocks quarantine folder creation").unwrap();
        assert_eq!(store.clear_all().unwrap(), 1);
        assert_eq!(fs::read(&changed).unwrap(), b"changed private source bytes");
        assert!(private_entries.join("1").is_dir());
        drop(store);

        let mut reopened = RecordingSourceStore::open(private.clone());
        assert_eq!(fs::read(&changed).unwrap(), b"changed private source bytes");
        assert!(movie_path.is_file(), "user export is untouched");
        fs::remove_file(&preserved).unwrap();
        assert_eq!(reopened.clear_all().unwrap(), 1);
        assert!(!changed.exists());
        let quarantined: Vec<_> = fs::read_dir(&preserved)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(quarantined.len(), 1);
        assert_eq!(
            fs::read(quarantined[0].join("mic-0.wav")).unwrap(),
            b"changed private source bytes"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn changed_private_source_is_preserved_instead_of_deleted() {
        let root = folder("changed");
        let private = root.join("private");
        let mut store = RecordingSourceStore::open(private.clone());
        let draft = draft(&root, "rec-changed", DAY);
        let access = store.put(draft, DAY, ArchiveRetention::Week).unwrap();
        let changed = access.files[0].path.clone();
        drop(access);
        fs::write(&changed, b"replacement bytes").unwrap();
        assert_eq!(store.clear_all().unwrap(), 1);
        assert!(!changed.exists());
        let preserved = private.join(FOLDER).join(PRESERVED);
        let entries: Vec<_> = fs::read_dir(preserved)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].join("mic-0.wav").is_file());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn recording_budget_preflights_oversized_drafts_before_copying_or_evicting() {
        let root = folder("budget-preflight");
        let private = root.join("private");
        let limits = ArchiveLimits {
            max_entries: 4,
            max_bytes: DRAFT_BYTES * 2,
        };
        let mut store = RecordingSourceStore::open_with_limits(private.clone(), limits);
        let existing = draft(&root, "rec-budget-keep", DAY);
        let existing_movie = existing.movie;
        let access = store.put(existing, DAY, ArchiveRetention::Week).unwrap();
        let existing_files: Vec<_> = access.files.iter().map(|file| file.path.clone()).collect();
        drop(access);
        let entries_dir = private.join(FOLDER).join(ENTRIES);
        let before = fs::read_dir(&entries_dir).unwrap().count();

        let mut oversized = draft(&root, "rec-budget-big", DAY + 1);
        let big = root.join("rec-budget-big-mic.wav");
        fs::write(&big, vec![0u8; limits.max_bytes as usize + 1]).unwrap();
        oversized.files = vec![RecordingSourceInput {
            path: big,
            kind: RecordingSourceKind::Mic,
            offset_ms: 0,
        }];
        let error = store
            .put(oversized, DAY + 1, ArchiveRetention::Week)
            .err()
            .expect("oversized recording must be rejected");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("budget"));
        assert!(existing_files.iter().all(|file| file.is_file()));
        assert!(store.open_by_identity(existing_movie).unwrap().is_some());
        assert_eq!(fs::read_dir(&entries_dir).unwrap().count(), before);
        assert_eq!(
            fs::read_dir(private.join(FOLDER).join(STAGING))
                .unwrap()
                .count(),
            0
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn recording_budget_evicts_oldest_on_put_and_preserves_active_lease() {
        let root = folder("budget-put-count");
        let private = root.join("private");
        let limits = ArchiveLimits {
            max_entries: 1,
            max_bytes: DRAFT_BYTES * 4,
        };
        let mut store = RecordingSourceStore::open_with_limits(private.clone(), limits);
        let first = draft(&root, "rec-budget-first", DAY);
        let first_movie = first.movie;
        let first_access = store.put(first, DAY, ArchiveRetention::Week).unwrap();
        let first_files: Vec<_> = first_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();

        let second = draft(&root, "rec-budget-second", DAY + 1);
        let second_movie = second.movie;
        let second_access = store.put(second, DAY + 1, ArchiveRetention::Week).unwrap();
        let second_files: Vec<_> = second_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(second_access);

        assert!(
            first_files.iter().all(|file| file.is_file()),
            "active lease keeps evicted sources alive"
        );
        assert!(second_files.iter().all(|file| file.is_file()));
        assert!(store.open_by_identity(first_movie).unwrap().is_none());
        assert!(store.open_by_identity(second_movie).unwrap().is_some());
        drop(first_access);
        assert!(first_files.iter().all(|file| !file.exists()));
        assert!(second_files.iter().all(|file| file.is_file()));
        assert!(root.join("rec-budget-first.mp4").is_file());
        assert!(root.join("rec-budget-second-mic.wav").is_file());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn recording_budget_evicts_oldest_by_bytes_on_put() {
        let root = folder("budget-put-bytes");
        let private = root.join("private");
        let limits = ArchiveLimits {
            max_entries: 10,
            max_bytes: DRAFT_BYTES * 2,
        };
        let mut store = RecordingSourceStore::open_with_limits(private.clone(), limits);
        let first = draft(&root, "rec-bytes-first", DAY);
        let first_movie = first.movie;
        let first_access = store.put(first, DAY, ArchiveRetention::Week).unwrap();
        let first_files: Vec<_> = first_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(first_access);
        let second = draft(&root, "rec-bytes-second", DAY + 1);
        let second_movie = second.movie;
        let second_access = store.put(second, DAY + 1, ArchiveRetention::Week).unwrap();
        let second_files: Vec<_> = second_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(second_access);
        let third = draft(&root, "rec-bytes-third", DAY + 2);
        let third_movie = third.movie;
        let third_access = store.put(third, DAY + 2, ArchiveRetention::Week).unwrap();
        let third_files: Vec<_> = third_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(third_access);

        assert!(first_files.iter().all(|file| !file.exists()));
        assert!(second_files.iter().all(|file| file.is_file()));
        assert!(third_files.iter().all(|file| file.is_file()));
        assert!(store.open_by_identity(first_movie).unwrap().is_none());
        assert!(store.open_by_identity(second_movie).unwrap().is_some());
        assert!(store.open_by_identity(third_movie).unwrap().is_some());
        assert!(root.join("rec-bytes-first.mp4").is_file());
        assert!(root.join("rec-bytes-second.mp4").is_file());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn recording_budget_evicts_oldest_on_prune_and_preserves_active_lease() {
        let root = folder("budget-prune");
        let private = root.join("private");
        let mut store = RecordingSourceStore::open(private.clone());
        let first = draft(&root, "rec-prune-first", DAY);
        let first_movie = first.movie;
        let first_access = store.put(first, DAY, ArchiveRetention::Week).unwrap();
        let first_files: Vec<_> = first_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(first_access);
        let second = draft(&root, "rec-prune-second", DAY + 1);
        let second_movie = second.movie;
        let second_access = store.put(second, DAY + 1, ArchiveRetention::Week).unwrap();
        let second_files: Vec<_> = second_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(second_access);
        drop(store);

        let limits = ArchiveLimits {
            max_entries: 10,
            max_bytes: DRAFT_BYTES,
        };
        let mut tightened = RecordingSourceStore::open_with_limits(private.clone(), limits);
        let held = tightened.open_by_identity(first_movie).unwrap().unwrap();
        assert_eq!(tightened.prune(DAY + 2, ArchiveRetention::Week).unwrap(), 1);
        assert!(
            first_files.iter().all(|file| file.is_file()),
            "active lease keeps evicted sources alive"
        );
        assert!(second_files.iter().all(|file| file.is_file()));
        assert!(tightened.open_by_identity(first_movie).unwrap().is_none());
        assert!(tightened.open_by_identity(second_movie).unwrap().is_some());
        drop(held);
        assert!(first_files.iter().all(|file| !file.exists()));
        assert!(second_files.iter().all(|file| file.is_file()));
        assert!(root.join("rec-prune-first.mp4").is_file());
        assert!(root.join("rec-prune-second.mp4").is_file());
        let _ = fs::remove_dir_all(root);
    }

    fn visual_draft(root: &Path, id: &str, at_ms: u64) -> RecordingSourceDraft {
        let movie = root.join(format!("{id}.mp4"));
        fs::write(&movie, b"movie").unwrap();
        let mut files = Vec::new();
        for (suffix, kind, bytes, offset_ms) in [
            (
                "-mic.wav",
                RecordingSourceKind::Mic,
                b"mic-bytes".as_slice(),
                -120,
            ),
            (
                "-system.m4a",
                RecordingSourceKind::System,
                b"system-bytes".as_slice(),
                35,
            ),
            (
                "-clean.mp4",
                RecordingSourceKind::Clean,
                b"clean-bytes".as_slice(),
                0,
            ),
            (
                "-camera.mov",
                RecordingSourceKind::Camera,
                b"camera-bytes".as_slice(),
                -45,
            ),
            (
                "-effects.json",
                RecordingSourceKind::Effects,
                b"effects-bytes".as_slice(),
                0,
            ),
        ] {
            let path = root.join(format!("{id}{suffix}"));
            fs::write(&path, bytes).unwrap();
            files.push(RecordingSourceInput {
                path,
                kind,
                offset_ms,
            });
        }
        RecordingSourceDraft {
            capture_id: id.into(),
            history_key: format!("legacy-{id}"),
            at_ms,
            movie: RecordingIdentity::read(&movie).unwrap(),
            files,
        }
    }

    #[test]
    fn visual_sources_roundtrip_reopen_and_keep_audio_files() {
        let root = folder("visual-roundtrip");
        let private = root.join("private");
        let mut store = RecordingSourceStore::open(private.clone());
        let draft = visual_draft(&root, "rec-visual", DAY);
        let movie = draft.movie;
        let access = store.put(draft, DAY, ArchiveRetention::Week).unwrap();
        let kinds: Vec<_> = access.files.iter().map(|file| file.kind).collect();
        assert_eq!(
            kinds,
            [
                RecordingSourceKind::Mic,
                RecordingSourceKind::System,
                RecordingSourceKind::Clean,
                RecordingSourceKind::Camera,
                RecordingSourceKind::Effects,
            ]
        );
        let offsets: Vec<_> = access.files.iter().map(|file| file.offset_ms).collect();
        assert_eq!(offsets, [-120, 35, 0, -45, 0]);
        let visual_names: Vec<_> = access
            .files
            .iter()
            .skip(2)
            .map(|file| file.path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(
            visual_names,
            ["clean-2.mp4", "camera-3.mov", "effects-4.json"]
        );
        assert_eq!(fs::read(&access.files[2].path).unwrap(), b"clean-bytes");
        assert_eq!(fs::read(&access.files[3].path).unwrap(), b"camera-bytes");
        assert_eq!(fs::read(&access.files[4].path).unwrap(), b"effects-bytes");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in &access.files[2..] {
                let mode = fs::metadata(&file.path).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o600);
            }
        }
        drop(access);
        drop(store);

        let store = RecordingSourceStore::open(private);
        let reopened = store.open_by_identity(movie).unwrap().unwrap();
        assert_eq!(reopened.files.len(), 5);
        assert_eq!(reopened.files[3].kind, RecordingSourceKind::Camera);
        assert!(reopened.files.iter().all(|file| file.path.is_file()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn visual_sources_expire_clear_and_defer_deletion_under_lease() {
        let root = folder("visual-lifecycle");
        let private = root.join("private");
        let mut store = RecordingSourceStore::open(private);
        let first = visual_draft(&root, "rec-visual-old", DAY);
        let first_movie = root.join("rec-visual-old.mp4");
        let first_access = store.put(first, DAY, ArchiveRetention::Week).unwrap();
        let first_files: Vec<_> = first_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        drop(first_access);

        let second = visual_draft(&root, "rec-visual-held", 2 * DAY);
        let second_movie = second.movie;
        let second_access = store.put(second, 2 * DAY, ArchiveRetention::Week).unwrap();
        let second_files: Vec<_> = second_access
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        assert_eq!(store.prune(8 * DAY, ArchiveRetention::Week).unwrap(), 1);
        assert!(first_files.iter().all(|file| !file.exists()));
        assert!(second_files.iter().all(|file| file.is_file()));
        assert!(first_movie.is_file());
        assert_eq!(store.clear_all().unwrap(), 1);
        assert!(second_files.iter().all(|file| file.is_file()));
        assert!(store.open_by_identity(second_movie).unwrap().is_none());
        drop(second_access);
        assert!(second_files.iter().all(|file| !file.exists()));
        assert!(root.join("rec-visual-held.mp4").is_file());
        assert!(root.join("rec-visual-held-clean.mp4").is_file());
        assert!(root.join("rec-visual-held-camera.mov").is_file());
        assert!(root.join("rec-visual-held-effects.json").is_file());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn duplicate_visual_kinds_and_bad_visual_offsets_are_rejected() {
        let root = folder("visual-validation");
        let private = root.join("private");
        let mut store = RecordingSourceStore::open(private.clone());
        store.ensure_layout().unwrap();
        let entries_dir = private.join(FOLDER).join(ENTRIES);
        let staging_dir = private.join(FOLDER).join(STAGING);

        let mut duplicate = visual_draft(&root, "rec-visual-duplicate", DAY);
        let movie = duplicate.movie;
        let extra_clean = root.join("rec-visual-duplicate-clean-2.mp4");
        fs::write(&extra_clean, b"clean-again").unwrap();
        duplicate.files.push(RecordingSourceInput {
            path: extra_clean,
            kind: RecordingSourceKind::Clean,
            offset_ms: 0,
        });
        let error = store
            .put(duplicate, DAY, ArchiveRetention::Week)
            .err()
            .expect("duplicate visual kind must be rejected");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("one clean, camera, and effects"));
        assert!(store.open_by_identity(movie).unwrap().is_none());

        let mut bad_offset = visual_draft(&root, "rec-visual-offset", DAY);
        let movie = bad_offset.movie;
        bad_offset.files[2].offset_ms = 1;
        let error = store
            .put(bad_offset, DAY, ArchiveRetention::Week)
            .err()
            .expect("clean video offset must be zero");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("invalid visual offset"));
        assert!(store.open_by_identity(movie).unwrap().is_none());

        let mut bad_effects = visual_draft(&root, "rec-visual-effects-offset", DAY);
        let movie = bad_effects.movie;
        bad_effects.files[4].offset_ms = -1;
        let error = store
            .put(bad_effects, DAY, ArchiveRetention::Week)
            .err()
            .expect("effects manifest offset must be zero");
        assert!(error.to_string().contains("invalid visual offset"));
        assert!(store.open_by_identity(movie).unwrap().is_none());
        assert_eq!(fs::read_dir(&entries_dir).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&staging_dir).unwrap().count(), 0);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn source_file_cap_includes_visual_kinds() {
        let root = folder("visual-file-cap");
        let private = root.join("private");
        let mut store = RecordingSourceStore::open(private.clone());
        store.ensure_layout().unwrap();
        let mut draft = visual_draft(&root, "rec-visual-cap", DAY);
        let movie = draft.movie;
        draft.files.retain(|file| {
            !matches!(
                file.kind,
                RecordingSourceKind::System
                    | RecordingSourceKind::Camera
                    | RecordingSourceKind::Effects
            )
        });
        let mic = draft.files[0].path.clone();
        for index in 1..MAX_FILES - 1 {
            let path = root.join(format!("rec-visual-cap-mic-{index}.wav"));
            fs::write(&path, b"mic").unwrap();
            draft.files.push(RecordingSourceInput {
                path,
                kind: RecordingSourceKind::Mic,
                offset_ms: 0,
            });
        }
        assert_eq!(draft.files.len(), MAX_FILES);
        draft.files.push(RecordingSourceInput {
            path: mic,
            kind: RecordingSourceKind::Mic,
            offset_ms: 0,
        });
        let error = store
            .put(draft, DAY, ArchiveRetention::Week)
            .err()
            .expect("more than sixteen files must be rejected");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("invalid file count"));
        assert!(store.open_by_identity(movie).unwrap().is_none());
        assert_eq!(
            fs::read_dir(private.join(FOLDER).join(STAGING))
                .unwrap()
                .count(),
            0
        );
        let _ = fs::remove_dir_all(root);
    }
}
