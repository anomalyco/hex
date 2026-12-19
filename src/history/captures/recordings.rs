//! Saved recording references in the mixed capture index. Reading applies the
//! screenshot-history retention without pruning: recordings outside it stay in
//! the index for a longer setting. Forgetting removes one listing only, never
//! the user's exported movie.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(test)]
use super::CaptureEntry;
use super::{CaptureKind, CaptureStore, CaptureWord};

const DAY_MS: u64 = 24 * 60 * 60 * 1_000;
const LIST_CACHE_TTL: Duration = Duration::from_secs(2);
const MAX_LIST_RETRIES: usize = 3;

/// Identity of one exported movie file. Replacement, a symlink or a directory
/// at the same path never matches.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RecordingStamp {
    pub device: u64,
    pub inode: u64,
    pub bytes: u64,
    pub modified: SystemTime,
}

/// Exact snapshot identity required for a guarded recording removal.
#[derive(Clone, Copy, Debug)]
pub struct RecordingTarget<'a> {
    pub id: u64,
    pub at_ms: u64,
    pub file: &'a Path,
    pub stamp: RecordingStamp,
}

/// A recording listing whose exported file is currently a regular file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SavedRecording {
    pub id: u64,
    pub at_ms: u64,
    pub file: PathBuf,
    pub thumbnail: PathBuf,
    pub duration_ms: u64,
    pub stamp: RecordingStamp,
}

/// A recording's persisted words, read only for an editor handoff after exact
/// identity validation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecordingScript {
    pub duration_ms: u64,
    pub words: String,
    pub timed: Vec<CaptureWord>,
}

#[derive(Clone, Debug)]
struct RecordingCandidate {
    id: u64,
    at_ms: u64,
    file: PathBuf,
    thumbnail: PathBuf,
    duration_ms: u64,
}

impl RecordingCandidate {
    fn verify(self) -> Option<SavedRecording> {
        let stamp = regular_file_stamp(&self.file)?;
        Some(SavedRecording {
            id: self.id,
            at_ms: self.at_ms,
            file: self.file,
            thumbnail: self.thumbnail,
            duration_ms: self.duration_ms,
            stamp,
        })
    }
}

struct ListCache {
    revision: u64,
    days: u32,
    checked: Instant,
    rows: Vec<SavedRecording>,
}

static LIST_CACHE: OnceLock<Mutex<Option<ListCache>>> = OnceLock::new();

/// Identity of a regular file, without following symlinks.
pub fn regular_file_stamp(path: &Path) -> Option<RecordingStamp> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.file_type().is_file() {
        return None;
    }
    #[cfg(unix)]
    let (device, inode) = {
        use std::os::unix::fs::MetadataExt;
        (metadata.dev(), metadata.ino())
    };
    #[cfg(not(unix))]
    let (device, inode) = (0, 0);
    Some(RecordingStamp {
        device,
        inode,
        bytes: metadata.len(),
        modified: metadata.modified().unwrap_or(UNIX_EPOCH),
    })
}

fn history_days(days: u32) -> u32 {
    super::ArchiveRetention::from_days(days).days()
}

/// The live history gate and effective retention. Callers taking a store lock
/// read this while holding that lock for the final guarded mutation.
pub(super) fn live_history_days() -> Option<u32> {
    if !crate::labs::screenshots() {
        return None;
    }
    let settings = crate::app_settings::screenshot_settings();
    settings
        .history_enabled
        .then(|| history_days(settings.history_days))
}

fn within(rows: &[SavedRecording], days: u32, now_ms: u64) -> Vec<SavedRecording> {
    let max_age = u64::from(history_days(days)) * DAY_MS;
    rows.iter()
        .filter(|row| now_ms.saturating_sub(row.at_ms) < max_age)
        .cloned()
        .collect()
}

fn remove_thumbnail(store: &CaptureStore, id: u64) {
    let path = store.thumbnail(id);
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_file() => {
            if let Err(error) = std::fs::remove_file(path) {
                tracing::warn!(%error, "could not remove capture thumbnail");
            }
        }
        Ok(_) => tracing::warn!("capture thumbnail is not a regular file; kept"),
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            tracing::warn!(%error, "could not inspect capture thumbnail");
        }
        Err(_) => {}
    }
}

impl CaptureStore {
    fn candidate(&self, entry: &super::CaptureEntry) -> RecordingCandidate {
        RecordingCandidate {
            id: entry.id,
            at_ms: entry.at_ms,
            file: entry.file.clone(),
            thumbnail: self.thumbnail(entry.id),
            duration_ms: entry.duration_ms,
        }
    }

    /// Lightweight recording fields for the current index. File metadata is
    /// checked by the caller after this snapshot is taken, outside the shared
    /// store lock.
    fn recording_candidates(&self, days: u32, now_ms: u64) -> Vec<RecordingCandidate> {
        let max_age = u64::from(history_days(days)) * DAY_MS;
        let mut seen = HashSet::new();
        let mut duplicated = HashSet::new();
        for entry in &self.entries {
            if !seen.insert(entry.id) {
                duplicated.insert(entry.id);
            }
        }
        let mut rows: Vec<RecordingCandidate> = self
            .entries
            .iter()
            .filter(|entry| entry.kind == CaptureKind::Recording)
            .filter(|entry| now_ms.saturating_sub(entry.at_ms) < max_age)
            .filter(|entry| !duplicated.contains(&entry.id))
            .map(|entry| self.candidate(entry))
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse((row.at_ms, row.id)));
        rows
    }

    fn matching_recording(
        &self,
        id: u64,
        at_ms: u64,
        file: &Path,
        days: u32,
        now_ms: u64,
    ) -> Option<&super::CaptureEntry> {
        let max_age = u64::from(history_days(days)) * DAY_MS;
        let mut matches = self.entries.iter().filter(|entry| entry.id == id);
        let entry = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        (entry.kind == CaptureKind::Recording
            && entry.at_ms == at_ms
            && entry.file.as_path() == file
            && now_ms.saturating_sub(entry.at_ms) < max_age)
            .then_some(entry)
    }

    /// Saved recordings inside the screenshot history duration, newest first.
    /// This reads file identities only; it never expires or rewrites entries or
    /// removes a movie or thumbnail. Transcripts are omitted from this listing.
    #[cfg(test)]
    pub fn recordings(&self, days: u32, now_ms: u64) -> Vec<SavedRecording> {
        self.recording_candidates(days, now_ms)
            .into_iter()
            .filter_map(RecordingCandidate::verify)
            .collect()
    }

    /// Persisted words for one exact live recording, read only when handing it
    /// to the editor. Every identity check is fresh; no listing cache is used.
    pub fn recording_script(
        &self,
        id: u64,
        at_ms: u64,
        file: &Path,
        stamp: RecordingStamp,
        days: u32,
        now_ms: u64,
    ) -> Option<RecordingScript> {
        let entry = self.matching_recording(id, at_ms, file, days, now_ms)?;
        if regular_file_stamp(&entry.file)? != stamp {
            return None;
        }
        Some(RecordingScript {
            duration_ms: entry.duration_ms,
            words: entry.words.clone(),
            timed: entry.timed.clone(),
        })
    }

    fn forget_recording_at(
        &mut self,
        target: &RecordingTarget<'_>,
        retention: Option<(u32, u64)>,
    ) -> io::Result<bool> {
        let Some(position) = self.entries.iter().position(|entry| entry.id == target.id) else {
            return Ok(false);
        };
        if self
            .entries
            .iter()
            .filter(|entry| entry.id == target.id)
            .count()
            != 1
        {
            return Ok(false);
        }
        let entry = &self.entries[position];
        let expired = retention.is_some_and(|(days, now_ms)| {
            now_ms.saturating_sub(entry.at_ms) >= u64::from(days) * DAY_MS
        });
        if entry.kind != CaptureKind::Recording
            || entry.at_ms != target.at_ms
            || entry.file.as_path() != target.file
            || expired
            || regular_file_stamp(&entry.file) != Some(target.stamp)
        {
            return Ok(false);
        }
        let mut next = self.entries.clone();
        next.remove(position);
        self.persist_entries(&next)?;
        self.entries = next;
        remove_thumbnail(self, target.id);
        Ok(true)
    }

    /// Final guarded removal: live Lab/opt-in gate, matching expected
    /// retention, current expiry, exact identity and listing must all hold.
    /// The shared wrapper reads the live gate while holding this store's lock.
    pub fn forget_recording_guarded(
        &mut self,
        target: &RecordingTarget<'_>,
        expected_days: u32,
        live_days: Option<u32>,
        now_ms: u64,
    ) -> io::Result<bool> {
        let days = history_days(expected_days);
        if live_days.map(history_days) != Some(days) {
            return Ok(false);
        }
        self.forget_recording_at(target, Some((days, now_ms)))
    }
}

/// Shared-store recordings for the effective screenshot history duration.
/// Validated file metadata is cached for a short interval per index revision,
/// with expiry reapplied at read time and periodic file revalidation.
pub fn list_recordings(days: u32) -> Vec<SavedRecording> {
    let days = history_days(days);
    let now_ms = super::super::now_ms();
    let cache = LIST_CACHE.get_or_init(|| Mutex::new(None));
    for _ in 0..MAX_LIST_RETRIES {
        let (revision, candidates) = {
            let Some(store) = super::shared() else {
                return Vec::new();
            };
            let revision = super::revision();
            {
                let guard = cache.lock().unwrap_or_else(|error| error.into_inner());
                if let Some(cached) = guard.as_ref()
                    && cached.revision == revision
                    && cached.days == days
                    && cached.checked.elapsed() < LIST_CACHE_TTL
                {
                    return within(&cached.rows, days, now_ms);
                }
            }
            let candidates = store.recording_candidates(days, now_ms);
            (revision, candidates)
        };
        let rows: Vec<SavedRecording> = candidates
            .into_iter()
            .filter_map(RecordingCandidate::verify)
            .collect();
        {
            let Some(_store) = super::shared() else {
                return Vec::new();
            };
            if super::revision() != revision {
                // A changed revision invalidates the verified rows; retry.
                continue;
            }
            let result = within(&rows, days, now_ms);
            let mut guard = cache.lock().unwrap_or_else(|error| error.into_inner());
            *guard = Some(ListCache {
                revision,
                days,
                checked: Instant::now(),
                rows,
            });
            return result;
        }
    }
    Vec::new()
}

/// Fresh, uncached exact resolution for one recording action. File metadata is
/// checked after the index snapshot has released the shared store lock.
pub fn resolve_recording(
    id: u64,
    at_ms: u64,
    file: &Path,
    stamp: RecordingStamp,
    days: u32,
) -> Option<SavedRecording> {
    let now_ms = super::super::now_ms();
    let candidate = {
        let store = super::shared()?;
        store.candidate(store.matching_recording(id, at_ms, file, days, now_ms)?)
    };
    let recording = candidate.verify()?;
    (recording.stamp == stamp).then_some(recording)
}

/// Shared-store recordings for the effective screenshot history duration.
pub fn recording_script(
    id: u64,
    at_ms: u64,
    file: &Path,
    stamp: RecordingStamp,
    days: u32,
) -> Option<RecordingScript> {
    let store = super::shared()?;
    store.recording_script(id, at_ms, file, stamp, days, super::super::now_ms())
}

/// Final guarded forgetting under the shared store lock. The live Lab/opt-in
/// gate and effective retention are read inside that lock before mutation.
pub fn forget_recording_guarded(
    target: &RecordingTarget<'_>,
    expected_days: u32,
) -> io::Result<bool> {
    let Some(mut store) = super::shared() else {
        return Ok(false);
    };
    let live_days = live_history_days();
    let now_ms = super::super::now_ms();
    let removed = store.forget_recording_guarded(target, expected_days, live_days, now_ms)?;
    if removed {
        super::remove_recording_sources(&[super::legacy_history_key(target.id, target.file)]);
    }
    Ok(removed)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::history::captures::{CaptureDraft, CaptureStore};

    const DAY: u64 = 24 * 60 * 60 * 1_000;

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("hex-recordings-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn movie(root: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = root.join(format!("{name}.mp4"));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn record_recording(store: &mut CaptureStore, file: PathBuf, at_ms: u64) -> u64 {
        store
            .record(
                CaptureDraft {
                    kind: CaptureKind::Recording,
                    file,
                    size: [1280, 720],
                    duration_ms: 42_000,
                    words: "trim this".into(),
                    timed: vec![CaptureWord {
                        t0: 100,
                        t1: 400,
                        text: "trim".into(),
                    }],
                    thumbnail_png: b"recording-thumb".to_vec(),
                },
                at_ms,
            )
            .unwrap()
    }

    fn record_shot(store: &mut CaptureStore, file: PathBuf, at_ms: u64) -> u64 {
        store
            .record(
                CaptureDraft {
                    kind: CaptureKind::Shot,
                    file,
                    size: [1280, 720],
                    duration_ms: 0,
                    words: "a shot".into(),
                    timed: Vec::new(),
                    thumbnail_png: b"shot-thumb".to_vec(),
                },
                at_ms,
            )
            .unwrap()
    }

    fn ids(store: &CaptureStore, days: u32, now_ms: u64) -> Vec<u64> {
        store
            .recordings(days, now_ms)
            .into_iter()
            .map(|row| row.id)
            .collect()
    }

    fn stored(store: &CaptureStore) -> &[CaptureEntry] {
        &store.entries
    }

    fn forget(
        store: &mut CaptureStore,
        id: u64,
        at_ms: u64,
        file: &Path,
        stamp: RecordingStamp,
    ) -> io::Result<bool> {
        store.forget_recording_at(
            &RecordingTarget {
                id,
                at_ms,
                file,
                stamp,
            },
            None,
        )
    }

    fn target<'a>(
        id: u64,
        at_ms: u64,
        file: &'a Path,
        stamp: RecordingStamp,
    ) -> RecordingTarget<'a> {
        RecordingTarget {
            id,
            at_ms,
            file,
            stamp,
        }
    }

    #[test]
    fn recordings_use_screenshot_retention_without_deleting_older_entries() {
        let temp = Temp::new("retention");
        let root = temp.path();
        let mut store = CaptureStore::open(root.join("captures"));
        let base = 100 * DAY;
        let old = record_recording(&mut store, movie(root, "old", b"old"), base);
        let boundary = record_recording(&mut store, movie(root, "boundary", b"edge"), base + DAY);
        let recent = record_recording(&mut store, movie(root, "recent", b"recent"), base + 6 * DAY);
        let fresh = record_recording(
            &mut store,
            movie(root, "fresh", b"fresh"),
            base + 8 * DAY - 12 * 60 * 60 * 1_000,
        );
        let shot = record_shot(&mut store, movie(root, "still", b"still"), base + 6 * DAY);
        let now = base + 8 * DAY;
        assert_eq!(ids(&store, 1, now), [fresh]);
        assert_eq!(ids(&store, 3, now), [fresh, recent]);
        assert_eq!(ids(&store, 7, now), [fresh, recent]);
        assert_eq!(ids(&store, 30, now), [fresh, recent, boundary, old]);
        assert_eq!(
            ids(&store, 2, now),
            [fresh, recent],
            "stale duration uses seven days"
        );
        assert!(!ids(&store, 30, now).contains(&shot));

        for id in [old, boundary, recent, fresh, shot] {
            assert!(store.thumbnail(id).exists(), "reading keeps thumbnail");
        }
        let reopened = CaptureStore::open(root.join("captures"));
        assert_eq!(stored(&reopened).len(), 5, "reading never deletes entries");
        assert_eq!(ids(&reopened, 30, now).len(), 4);
    }

    #[test]
    fn recording_script_is_read_only_for_an_exact_live_recording() {
        let temp = Temp::new("script");
        let root = temp.path();
        let mut store = CaptureStore::open(root.join("captures"));
        let at = 10 * DAY;
        let file = movie(root, "clip", b"movie bytes");
        let id = record_recording(&mut store, file.clone(), at);
        let stamp = regular_file_stamp(&file).unwrap();

        let script = store
            .recording_script(id, at, &file, stamp, 7, at + DAY)
            .unwrap();
        assert_eq!(script.duration_ms, 42_000);
        assert_eq!(script.words, "trim this");
        assert_eq!(script.timed.len(), 1);
        assert!(
            store
                .recording_script(id, at + 1, &file, stamp, 7, at + DAY)
                .is_none()
        );
        assert!(
            store
                .recording_script(id, at, root, stamp, 7, at + DAY)
                .is_none()
        );
        assert!(
            store
                .recording_script(id, at, &file, stamp, 7, at + 8 * DAY)
                .is_none()
        );

        let shot_file = movie(root, "still", b"still");
        let shot = record_shot(&mut store, shot_file.clone(), at);
        assert!(
            store
                .recording_script(
                    shot,
                    at,
                    &shot_file,
                    regular_file_stamp(&shot_file).unwrap(),
                    7,
                    at + 1,
                )
                .is_none()
        );
        assert_eq!(std::fs::read(&file).unwrap(), b"movie bytes");
    }

    #[test]
    fn forgetting_revalidates_identity_path_timestamp_and_kind() {
        let temp = Temp::new("revalidate");
        let root = temp.path();
        let mut store = CaptureStore::open(root.join("captures"));
        let at = 10 * DAY;
        let target_file = movie(root, "target", b"movie-one");
        let target = record_recording(&mut store, target_file.clone(), at);
        let other_file = movie(root, "other", b"movie-two");
        let other = record_recording(&mut store, other_file.clone(), at + 1);
        let shot_file = movie(root, "shot", b"not-a-movie");
        let shot = record_shot(&mut store, shot_file.clone(), at + 2);
        let stamp = regular_file_stamp(&target_file).unwrap();
        let wrong_path = movie(root, "elsewhere", b"movie-one");

        assert!(!forget(&mut store, target, at + 1, &target_file, stamp).unwrap());
        assert!(!forget(&mut store, target, at, &wrong_path, stamp).unwrap());
        assert!(!forget(&mut store, other, at + 1, &target_file, stamp).unwrap());
        let shot_stamp = regular_file_stamp(&shot_file).unwrap();
        assert!(!forget(&mut store, shot, at + 2, &shot_file, shot_stamp).unwrap());
        assert_eq!(std::fs::read(&target_file).unwrap(), b"movie-one");
        assert_eq!(std::fs::read(&wrong_path).unwrap(), b"movie-one");
        for id in [target, other, shot] {
            assert!(store.thumbnail(id).exists());
        }

        // Replacing the path invalidates the old snapshot, and forgetting
        // never removes or rewrites the replacement.
        std::fs::remove_file(&target_file).unwrap();
        std::fs::write(&target_file, b"unrelated replacement movie").unwrap();
        assert!(!forget(&mut store, target, at, &target_file, stamp).unwrap());
        assert_eq!(
            std::fs::read(&target_file).unwrap(),
            b"unrelated replacement movie"
        );
        assert!(store.thumbnail(target).exists());
        assert!(stored(&store).iter().any(|entry| entry.id == target));

        let gone_file = movie(root, "gone", b"keep this export");
        let gone = record_recording(&mut store, gone_file.clone(), at + 3);
        let gone_stamp = regular_file_stamp(&gone_file).unwrap();
        assert!(store.thumbnail(gone).exists());
        assert!(forget(&mut store, gone, at + 3, &gone_file, gone_stamp).unwrap());
        assert_eq!(std::fs::read(&gone_file).unwrap(), b"keep this export");
        assert!(!store.thumbnail(gone).exists());
        assert!(!forget(&mut store, gone, at + 3, &gone_file, gone_stamp).unwrap());

        let reopened = CaptureStore::open(root.join("captures"));
        let remaining: Vec<u64> = stored(&reopened).iter().map(|entry| entry.id).collect();
        assert_eq!(remaining, [target, other, shot]);
        for id in [target, other, shot] {
            assert!(reopened.thumbnail(id).exists());
        }
        assert_eq!(std::fs::read(&other_file).unwrap(), b"movie-two");
    }

    #[cfg(unix)]
    #[test]
    fn forgetting_refuses_a_symlink_replacement_and_keeps_both_files() {
        use std::os::unix::fs::symlink;

        let temp = Temp::new("symlink");
        let root = temp.path();
        let mut store = CaptureStore::open(root.join("captures"));
        let at = 10 * DAY;
        let file = movie(root, "movie", b"original movie");
        let id = record_recording(&mut store, file.clone(), at);
        let stamp = regular_file_stamp(&file).unwrap();
        let unrelated = root.join("unrelated.txt");
        std::fs::write(&unrelated, b"unrelated data").unwrap();

        std::fs::remove_file(&file).unwrap();
        symlink(&unrelated, &file).unwrap();
        assert!(regular_file_stamp(&file).is_none());
        assert!(!forget(&mut store, id, at, &file, stamp).unwrap());
        let target_stamp = regular_file_stamp(&unrelated).unwrap();
        assert!(!forget(&mut store, id, at, &file, target_stamp).unwrap());
        assert!(
            std::fs::symlink_metadata(&file)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read(&unrelated).unwrap(), b"unrelated data");
        assert!(store.thumbnail(id).exists());
        assert!(stored(&store).iter().any(|entry| entry.id == id));
    }

    #[test]
    fn guarded_forgetting_needs_live_gate_matching_days_and_fresh_retention() {
        let temp = Temp::new("guarded");
        let root = temp.path();
        let mut store = CaptureStore::open(root.join("captures"));
        let at = 10 * DAY;
        let file = movie(root, "guarded", b"keep movie");
        let id = record_recording(&mut store, file.clone(), at);
        let stamp = regular_file_stamp(&file).unwrap();
        let current = target(id, at, &file, stamp);

        assert!(
            !store
                .forget_recording_guarded(&current, 7, None, at + DAY)
                .unwrap(),
            "Lab or opt-in off"
        );
        assert!(
            !store
                .forget_recording_guarded(&current, 7, Some(30), at + DAY)
                .unwrap(),
            "retention changed while removal was pending"
        );
        assert!(
            !store
                .forget_recording_guarded(&current, 7, Some(7), at + 8 * DAY)
                .unwrap(),
            "expired under the expected retention"
        );
        let wrong_time = target(id, at + 1, &file, stamp);
        assert!(
            !store
                .forget_recording_guarded(&wrong_time, 7, Some(7), at + DAY)
                .unwrap(),
            "timestamp mismatch"
        );
        let stale_stamp = RecordingStamp {
            bytes: stamp.bytes + 1,
            ..stamp
        };
        let stale = target(id, at, &file, stale_stamp);
        assert!(
            !store
                .forget_recording_guarded(&stale, 7, Some(7), at + DAY)
                .unwrap(),
            "identity mismatch"
        );
        assert_eq!(std::fs::read(&file).unwrap(), b"keep movie");
        assert!(store.thumbnail(id).exists());
        assert_eq!(stored(&store).len(), 1);

        assert!(
            store
                .forget_recording_guarded(&current, 7, Some(7), at + DAY)
                .unwrap()
        );
        assert_eq!(std::fs::read(&file).unwrap(), b"keep movie");
        assert!(!store.thumbnail(id).exists());
        assert!(stored(&store).is_empty());
    }

    #[test]
    fn forgetting_one_duplicate_listing_keeps_the_other_and_the_movie() {
        let temp = Temp::new("duplicates");
        let root = temp.path();
        let mut store = CaptureStore::open(root.join("captures"));
        let at = 10 * DAY;
        let file = movie(root, "shared", b"user movie");
        let first = record_recording(&mut store, file.clone(), at);
        let second = record_recording(&mut store, file.clone(), at);
        let stamp = regular_file_stamp(&file).unwrap();
        assert_eq!(ids(&store, 30, at + 1), [second, first]);

        assert!(forget(&mut store, first, at, &file, stamp).unwrap());
        assert_eq!(stored(&store).len(), 1);
        assert_eq!(stored(&store)[0].id, second);
        assert!(!store.thumbnail(first).exists());
        assert!(store.thumbnail(second).exists());
        assert_eq!(std::fs::read(&file).unwrap(), b"user movie");

        assert!(forget(&mut store, second, at, &file, stamp).unwrap());
        assert!(stored(&store).is_empty());
        assert_eq!(std::fs::read(&file).unwrap(), b"user movie");
    }
}
