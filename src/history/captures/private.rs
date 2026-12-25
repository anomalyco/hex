//! Owner-only, opt-in private screenshot archive.
//!
//! Saved files stay in the user's Screenshots folder and keep their v1
//! CaptureStore policy. This archive is separate: it stores private copies
//! of encoded screenshot originals and their previews only while history is
//! enabled, with its own 1/3/7/30-day policy, count cap, and byte budget.
//! Exports, annotations, legacy v1 entries, and unrelated recording files
//! are never touched. Raw recording sources have their own owner-only
//! retention subfolder tied to the same policy below.

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

mod recordings;
mod store;

type RecordingHistories = HashMap<String, PathBuf>;

#[cfg(all(target_os = "macos", hex_capture))]
pub(crate) use recordings::RecordingSourceLease;
pub(crate) use recordings::{
    RecordingIdentity, RecordingSourceAccess, RecordingSourceDraft, RecordingSourceStore,
};
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) use recordings::{RecordingSourceInput, RecordingSourceKind};
pub use store::ArchiveStore;

const VERSION: u32 = 1;
/// The default opt-in retention when private history is turned on.
pub const DEFAULT_ARCHIVE_DAYS: u32 = 7;
/// Hard entry cap for private history, in addition to the retention window.
pub const ARCHIVE_MAX_ENTRIES: usize = 500;
/// Hard media budget for private history (originals + previews). Oldest
/// entries are evicted first when this or the entry cap is exceeded.
pub const ARCHIVE_MAX_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ORIGINAL_BYTES: usize = 64 * 1024 * 1024;
const MAX_PREVIEW_BYTES: usize = 4 * 1024 * 1024;
const MAX_CAPTURE_ID_BYTES: usize = 256;
const MAX_INDEX_BYTES: u64 = 8 * 1024 * 1024;
const DAY_MS: u64 = 24 * 60 * 60 * 1_000;
const PRUNE_EVERY: Duration = Duration::from_secs(60 * 60);
const WAKE_COALESCE: Duration = Duration::from_millis(50);
const INDEX: &str = "index.json";
const ORIGINALS: &str = "originals";
const PREVIEWS: &str = "previews";
const STAGING: &str = "staging";
const PRESERVED: &str = "preserved";

/// The four retention choices for private screenshot history.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveRetention {
    Day,
    ThreeDays,
    #[default]
    Week,
    Month,
}

impl ArchiveRetention {
    /// Unknown saved values fall back to the seven-day default.
    pub const fn from_days(days: u32) -> Self {
        match days {
            1 => Self::Day,
            3 => Self::ThreeDays,
            30 => Self::Month,
            _ => Self::Week,
        }
    }

    pub const fn days(self) -> u32 {
        match self {
            Self::Day => 1,
            Self::ThreeDays => 3,
            Self::Week => 7,
            Self::Month => 30,
        }
    }

    pub const fn max_age_ms(self) -> u64 {
        self.days() as u64 * DAY_MS
    }
}

/// The runtime history toggle for producers and the hourly pruner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArchivePolicy {
    pub enabled: bool,
    pub days: u32,
}

impl ArchivePolicy {
    pub const fn new(enabled: bool, history_days: u32) -> Self {
        Self {
            enabled,
            days: ArchiveRetention::from_days(history_days).days(),
        }
    }

    pub const fn retention(self) -> ArchiveRetention {
        ArchiveRetention::from_days(self.days)
    }
}

impl Default for ArchivePolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            days: DEFAULT_ARCHIVE_DAYS,
        }
    }
}

/// Encoding of a private original. Screenshots only; movies are not archived here.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveFormat {
    #[default]
    Png,
    #[allow(dead_code)]
    Jpeg,
}

impl ArchiveFormat {
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
}

/// Explicit ownership marker in the private archive index.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveOwnership {
    /// A saved file referenced by the legacy v1 CaptureStore.
    #[default]
    #[allow(dead_code)]
    Export,
    /// A private original and preview owned by this archive.
    Private,
}

/// One private screenshot row for the history overlay.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ArchiveEntry {
    pub id: u64,
    pub at_ms: u64,
    /// The private original to Copy, Annotate, Pin, or Save As.
    pub original: PathBuf,
    /// The private PNG preview shown in the history overlay.
    pub thumbnail: PathBuf,
}

/// Encoded bytes for one opt-in private screenshot.
pub struct ArchiveDraft {
    /// Stable id shared with the producer/action runner; retries dedupe by this.
    pub capture_id: String,
    /// When the screenshot was taken, milliseconds since the Unix epoch.
    pub at_ms: u64,
    pub format: ArchiveFormat,
    /// The encoded full-resolution still, stored as a private original.
    pub original: Vec<u8>,
    /// The already-shrunk PNG preview stored beside the original.
    pub preview_png: Vec<u8>,
}

/// Hard caps for one archive; the defaults are the product limits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArchiveLimits {
    pub max_entries: usize,
    pub max_bytes: u64,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_entries: ARCHIVE_MAX_ENTRIES,
            max_bytes: ARCHIVE_MAX_BYTES,
        }
    }
}

/// What one prune or limit check removed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(dead_code)]
pub struct ArchivePruneReport {
    pub expired: usize,
    pub over_count: usize,
    pub over_budget: usize,
    pub invalid: usize,
    pub duplicates: usize,
    pub remaining: usize,
    pub bytes: u64,
}

/// Result of an explicit identity-checked removal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveRemoval {
    Removed,
    NotFound,
    /// A file at the recorded path no longer has the identity this archive
    /// wrote, so nothing was deleted.
    Changed,
}

fn policy_lock() -> MutexGuard<'static, ArchivePolicy> {
    static POLICY: OnceLock<Mutex<ArchivePolicy>> = OnceLock::new();
    POLICY
        .get_or_init(|| Mutex::new(ArchivePolicy::default()))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn recording_policy_lock() -> MutexGuard<'static, ArchivePolicy> {
    static POLICY: OnceLock<Mutex<ArchivePolicy>> = OnceLock::new();
    POLICY
        .get_or_init(|| Mutex::new(ArchivePolicy::default()))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn recording_policy() -> ArchivePolicy {
    *recording_policy_lock()
}

fn configure_recording_policy(enabled: bool, history_days: u32) {
    *recording_policy_lock() = ArchivePolicy::new(enabled, history_days);
}

/// The current opt-in policy used by producers and the hourly pruner.
pub fn archive_policy() -> ArchivePolicy {
    *policy_lock()
}

/// Whether private screenshot collection is currently enabled.
pub fn archive_enabled() -> bool {
    archive_policy().enabled
}

/// Applies opt-in settings from `ScreenshotSettings` (startup and every
/// settings apply) without blocking on disk work. Bursts of policy changes
/// coalesce into one queued wake; the cleanup worker reads the latest policy.
/// A profile that has never enabled history and has no existing archive gets
/// no worker and no files or folders. Existing archives are still cleaned on
/// startup and hourly while history is disabled.
pub fn archive_configure(enabled: bool, history_days: u32) {
    let policy = ArchivePolicy::new(enabled, history_days);
    *policy_lock() = policy;
    let recording_enabled =
        cfg!(all(target_os = "macos", hex_capture)) && enabled && crate::labs::capture();
    configure_recording_policy(recording_enabled, history_days);
    if cfg!(test) {
        return;
    }
    if let Some(ready) = SCHEDULER.get() {
        if let Some(scheduler) = ready {
            scheduler.wake();
        }
        return;
    }
    if enabled {
        if let Some(scheduler) = scheduler() {
            scheduler.wake();
        }
    } else {
        probe_existing_archive();
    }
}

fn private_folder_exists() -> bool {
    crate::app_paths::support_dir()
        .map(|support| support.join("captures").join("private").is_dir())
        .unwrap_or(false)
}

/// Checks for an existing archive once, off the settings path, so a profile
/// that never enabled history starts no scheduler and touches no files. An
/// existing archive starts the hourly cleanup worker even while disabled.
fn probe_existing_archive() {
    static PROBED: OnceLock<()> = OnceLock::new();
    if PROBED.set(()).is_err() {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("hex-screenshot-history-probe".into())
        .spawn(|| {
            if !private_folder_exists() {
                return;
            }
            if let Some(scheduler) = scheduler() {
                scheduler.wake();
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not check private screenshot history for cleanup");
    }
}

struct Scheduler {
    nudge: SyncSender<()>,
}

impl Scheduler {
    fn wake(&self) {
        let _ = self.nudge.try_send(());
    }
}

static SCHEDULER: OnceLock<Option<Scheduler>> = OnceLock::new();

fn scheduler() -> Option<&'static Scheduler> {
    SCHEDULER
        .get_or_init(|| {
            let (wake, woken) = sync_channel::<()>(1);
            let spawned = std::thread::Builder::new()
                .name("hex-screenshot-history".into())
                .spawn(move || cleanup_worker(woken));
            match spawned {
                Ok(_) => Some(Scheduler { nudge: wake }),
                Err(error) => {
                    tracing::warn!(%error, "could not start private screenshot history cleanup");
                    None
                }
            }
        })
        .as_ref()
}

fn cleanup_worker(woken: Receiver<()>) {
    loop {
        if matches!(
            woken.recv_timeout(PRUNE_EVERY),
            Err(RecvTimeoutError::Disconnected)
        ) {
            return;
        }
        // Let a burst of settings applies settle, then prune once with the
        // latest policy. The deadline is fixed so continuous nudges cannot
        // starve cleanup.
        let deadline = Instant::now() + WAKE_COALESCE;
        while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
            match woken.recv_timeout(remaining) {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        if let Err(error) = archive_prune() {
            tracing::warn!(%error, "could not prune private screenshot history");
        }
    }
}

fn shared_archive() -> io::Result<MutexGuard<'static, ArchiveStore>> {
    static STORE: OnceLock<Option<Mutex<ArchiveStore>>> = OnceLock::new();
    let store = STORE.get_or_init(|| match crate::app_paths::support_dir() {
        Ok(support) => Some(Mutex::new(ArchiveStore::open(
            support.join("captures").join("private"),
        ))),
        Err(error) => {
            tracing::warn!(%error, "no private screenshot history");
            None
        }
    });
    store
        .as_ref()
        .map(|store| store.lock().unwrap_or_else(|error| error.into_inner()))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "private screenshot history folder is unavailable",
            )
        })
}

fn shared_recording_sources() -> io::Result<MutexGuard<'static, RecordingSourceStore>> {
    static STORE: OnceLock<Option<Mutex<RecordingSourceStore>>> = OnceLock::new();
    let store = STORE.get_or_init(|| match crate::app_paths::support_dir() {
        Ok(support) => Some(Mutex::new(RecordingSourceStore::open(
            support.join("captures").join("private"),
        ))),
        Err(error) => {
            tracing::warn!(%error, "no private recording source retention");
            None
        }
    });
    store
        .as_ref()
        .map(|store| store.lock().unwrap_or_else(|error| error.into_inner()))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "private recording source folder is unavailable",
            )
        })
}

/// Caller holds the recording-source store lock; the recording policy is read
/// under it so disabling history cannot race with cleanup.
fn prune_recording_store(
    store: &mut RecordingSourceStore,
    now_ms: u64,
    histories: Option<&RecordingHistories>,
) -> io::Result<()> {
    let policy = recording_policy();
    if !policy.enabled {
        store.clear_all()?;
        return Ok(());
    }
    if let Some(histories) = histories {
        store.reconcile(now_ms, policy.retention(), histories)?;
    } else {
        store.prune(now_ms, policy.retention())?;
    }
    if !recording_policy().enabled {
        store.clear_all()?;
    }
    Ok(())
}

/// Caller holds the recording-source store lock; the recording policy is read
/// and rechecked under it to close the disable-versus-put race.
fn put_recording_store(
    store: &mut RecordingSourceStore,
    draft: RecordingSourceDraft,
    now_ms: u64,
    histories: Option<&RecordingHistories>,
) -> io::Result<Option<RecordingSourceAccess>> {
    let policy = recording_policy();
    if !policy.enabled {
        return Ok(None);
    }
    let Some(histories) = histories else {
        return Ok(None);
    };
    let Some(movie) = histories.get(&draft.history_key) else {
        return Ok(None);
    };
    if RecordingIdentity::read(movie) != Some(draft.movie) {
        return Ok(None);
    }
    store.reconcile(now_ms, policy.retention(), histories)?;
    let history_key = draft.history_key.clone();
    let access = store.put(draft, now_ms, policy.retention())?;
    if !recording_policy().enabled {
        let _ = store.remove_by_history_key(&history_key);
        drop(access);
        return Ok(None);
    }
    Ok(Some(access))
}

/// Caller holds the recording-source store lock; an open never runs after
/// history or the recording policy was disabled.
fn open_recording_store(
    store: &mut RecordingSourceStore,
    movie: RecordingIdentity,
    now_ms: u64,
    histories: Option<&RecordingHistories>,
) -> io::Result<Option<RecordingSourceAccess>> {
    let policy = recording_policy();
    if !policy.enabled {
        return Ok(None);
    }
    if let Some(histories) = histories {
        store.reconcile(now_ms, policy.retention(), histories)?;
    } else {
        store.prune(now_ms, policy.retention())?;
    }
    if !recording_policy().enabled {
        return Ok(None);
    }
    store.open_by_identity(movie)
}

fn prune_recording_sources(now_ms: u64) {
    let histories = super::durable_recording_histories();
    let Ok(mut store) = shared_recording_sources() else {
        return;
    };
    if let Err(error) = prune_recording_store(&mut store, now_ms, histories.as_ref()) {
        tracing::warn!(%error, "could not prune private recording sources");
    }
}

/// Prunes the shared private archive at `now_ms` with `days` retained.
pub fn archive_prune_at(now_ms: u64, days: u32) -> io::Result<ArchivePruneReport> {
    let pruned = (|| -> io::Result<ArchivePruneReport> {
        let mut store = shared_archive()?;
        store.prune(now_ms, ArchiveRetention::from_days(days))
    })();
    prune_recording_sources(now_ms);
    pruned
}

/// Prunes the shared private archive using the configured policy and now.
/// Recording sources follow their own policy: turning history off or leaving
/// the recording labs releases them, while still-image history keeps its
/// existing retention behavior.
pub fn archive_prune() -> io::Result<ArchivePruneReport> {
    let policy = archive_policy();
    archive_prune_at(super::super::now_ms(), policy.days)
}

/// Lists private history rows for the UI, pruning first so expiry refreshes
/// immediately without waiting for a new capture. Paths are owner-only files.
pub fn archive_list(days: u32) -> io::Result<Vec<ArchiveEntry>> {
    let now_ms = super::super::now_ms();
    let retention = ArchiveRetention::from_days(days);
    let listed = (|| -> io::Result<Vec<ArchiveEntry>> {
        let mut store = shared_archive()?;
        store.prune(now_ms, retention)?;
        Ok(store.list(now_ms, retention))
    })();
    prune_recording_sources(now_ms);
    listed
}

#[cfg(all(target_os = "macos", hex_capture))]
fn guarded_private_remove(
    store: &mut ArchiveStore,
    target: &super::recordings::RecordingTarget<'_>,
    expected_days: u32,
    live_days: Option<u32>,
    now_ms: u64,
) -> io::Result<bool> {
    let retention = ArchiveRetention::from_days(expected_days);
    if live_days
        .map(ArchiveRetention::from_days)
        .map(ArchiveRetention::days)
        != Some(retention.days())
    {
        return Ok(false);
    }
    if now_ms.saturating_sub(target.at_ms) >= retention.max_age_ms() {
        return Ok(false);
    }
    let rows = store.list(now_ms, retention);
    let mut matching = rows.iter().filter(|entry| entry.id == target.id);
    let Some(entry) = matching.next() else {
        return Ok(false);
    };
    if matching.next().is_some()
        || entry.at_ms != target.at_ms
        || entry.original.as_path() != target.file
        || super::regular_file_stamp(&entry.original) != Some(target.stamp)
    {
        return Ok(false);
    }
    Ok(matches!(store.remove(target.id)?, ArchiveRemoval::Removed))
}

/// Final guarded private removal under the archive lock: live Lab/opt-in gate,
/// matching expected retention, current expiry, exact snapshot identity, and
/// the archive's stored file identities must all hold before mutation.
#[cfg(all(target_os = "macos", hex_capture))]
pub fn archive_remove_guarded(
    target: &super::recordings::RecordingTarget<'_>,
    expected_days: u32,
) -> io::Result<bool> {
    let mut store = shared_archive()?;
    let live_days = super::recordings::live_history_days();
    let now_ms = super::super::now_ms();
    guarded_private_remove(&mut store, target, expected_days, live_days, now_ms)
}

/// Removes the private recording-source copy linked to a durable legacy
/// capture-history row. User exports are untouched.
pub(crate) fn archive_remove_recording_for_history(history_key: &str) -> io::Result<bool> {
    let mut store = shared_recording_sources()?;
    store
        .remove_by_history_key(history_key)
        .map(|removed| removed > 0)
}

/// Clears every private archive entry and its owner-only files, including
/// private recording-source copies. Exports, annotations, and legacy index
/// entries are untouched.
pub fn archive_clear() -> io::Result<usize> {
    let cleared = (|| -> io::Result<usize> {
        let mut store = shared_archive()?;
        store.clear()
    })();
    let recordings_cleared = (|| -> io::Result<usize> {
        let mut store = shared_recording_sources()?;
        store.clear_all()
    })();
    let cleared = cleared?;
    recordings_cleared?;
    Ok(cleared)
}

/// Synchronously stores a private screenshot when history is enabled.
/// Returns `None` when disabled; a duplicate `capture_id` returns the existing
/// entry without writing duplicate files.
pub fn archive_put(draft: ArchiveDraft) -> io::Result<Option<ArchiveEntry>> {
    let policy = archive_policy();
    if !policy.enabled {
        return Ok(None);
    }
    let now_ms = super::super::now_ms();
    let mut store = shared_archive()?;
    store.put(draft, now_ms, policy.retention()).map(Some)
}

/// Retains a recording's raw mic/system sources privately while the separate
/// recording policy is enabled and a durable matching movie row exists.
/// Returns `None` when history or either recording Lab is off, or when the
/// movie file no longer has the recorded identity.
pub fn archive_put_recording(
    draft: RecordingSourceDraft,
) -> io::Result<Option<RecordingSourceAccess>> {
    let histories = super::durable_recording_histories();
    let now_ms = super::super::now_ms();
    let mut store = shared_recording_sources()?;
    put_recording_store(&mut store, draft, now_ms, histories.as_ref())
}

/// Opens the retained private recording sources whose movie still has
/// `movie`'s stable identity, with a lease that survives concurrent removal.
pub fn archive_open_recording(
    movie: RecordingIdentity,
) -> io::Result<Option<RecordingSourceAccess>> {
    let histories = super::durable_recording_histories();
    let now_ms = super::super::now_ms();
    let mut store = shared_recording_sources()?;
    open_recording_store(&mut store, movie, now_ms, histories.as_ref())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::fs;

    const DAY: u64 = 24 * 60 * 60 * 1_000;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "hex-private-captures-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn draft(id: &str, at_ms: u64, payload: &[u8]) -> ArchiveDraft {
        let mut original = b"\x89PNG\r\n\x1a\n".to_vec();
        original.extend_from_slice(payload);
        ArchiveDraft {
            capture_id: id.into(),
            at_ms,
            format: ArchiveFormat::Png,
            original,
            preview_png: b"preview-png".to_vec(),
        }
    }

    #[test]
    fn archive_keeps_private_originals_previews_metadata_and_permissions_across_reopen() {
        let root = folder("reopen");
        let captures = root.join("private");
        let mut store = ArchiveStore::open(captures.clone());
        let entry = store
            .put(
                draft("shot-one", DAY, b"bytes"),
                DAY,
                ArchiveRetention::Week,
            )
            .unwrap();
        assert_eq!(
            fs::read(&entry.original).unwrap(),
            draft("shot-one", DAY, b"bytes").original
        );
        assert_eq!(fs::read(&entry.thumbnail).unwrap(), b"preview-png");
        let index = fs::read_to_string(captures.join("index.json")).unwrap();
        assert!(index.contains("\"ownership\":\"private\""));
        assert!(index.contains("\"capture_id\":\"shot-one\""));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode =
                |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&captures), 0o700);
            assert_eq!(mode(&captures.join("originals")), 0o700);
            assert_eq!(mode(&captures.join("previews")), 0o700);
            assert_eq!(mode(&entry.original), 0o600);
            assert_eq!(mode(&entry.thumbnail), 0o600);
            assert_eq!(mode(&captures.join("index.json")), 0o600);
        }
        drop(store);
        let store = ArchiveStore::open(captures.clone());
        let listed = store.list(DAY, ArchiveRetention::Week);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, entry.id);
        assert_eq!(listed[0].original, entry.original);
        assert_eq!(listed[0].thumbnail, entry.thumbnail);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn archive_lists_newest_first_and_retention_uses_exact_cutoffs() {
        for retention in [
            ArchiveRetention::Day,
            ArchiveRetention::ThreeDays,
            ArchiveRetention::Week,
            ArchiveRetention::Month,
        ] {
            let root = folder(&format!("cutoff-{}", retention.days()));
            let folder = root.join("private");
            let mut store = ArchiveStore::open(folder.clone());
            let base = 1_000 * DAY;
            let older = store
                .put(draft("older", base, b"one"), base, retention)
                .unwrap();
            let newer = store
                .put(
                    draft("newer", base + 1_000, b"two"),
                    base + 1_000,
                    retention,
                )
                .unwrap();
            let listed = store.list(base + retention.max_age_ms() - 1, retention);
            assert_eq!(
                listed.iter().map(|entry| entry.id).collect::<Vec<_>>(),
                [newer.id, older.id],
                "newest first at {} days",
                retention.days()
            );
            let cutoff = base + retention.max_age_ms();
            let report = store.prune(cutoff, retention).unwrap();
            assert_eq!(report.expired, 1);
            assert_eq!(report.remaining, 1);
            assert!(!older.original.exists());
            assert!(!older.thumbnail.exists());
            assert!(newer.original.exists());
            assert_eq!(store.list(cutoff, retention)[0].id, newer.id);
            assert!(
                store
                    .list(base + 1_000 + retention.max_age_ms(), retention)
                    .is_empty()
            );
            let _ = fs::remove_dir_all(root);
        }
        assert_eq!(ArchiveRetention::from_days(1), ArchiveRetention::Day);
        assert_eq!(ArchiveRetention::from_days(3), ArchiveRetention::ThreeDays);
        assert_eq!(ArchiveRetention::from_days(7), ArchiveRetention::Week);
        assert_eq!(ArchiveRetention::from_days(30), ArchiveRetention::Month);
        assert_eq!(ArchiveRetention::from_days(99), ArchiveRetention::Week);
        assert!(!ArchivePolicy::default().enabled);
        assert_eq!(ArchivePolicy::default().days, 7);
    }

    #[test]
    fn retry_with_the_same_capture_id_returns_the_existing_row_without_new_files() {
        let root = folder("dedupe");
        let folder = root.join("private");
        let mut store = ArchiveStore::open(folder.clone());
        let first = store
            .put(
                draft("same-capture", DAY, b"one"),
                DAY,
                ArchiveRetention::Week,
            )
            .unwrap();
        let retry = store
            .put(
                draft("same-capture", DAY + 100, b"different bytes"),
                DAY + 200,
                ArchiveRetention::Week,
            )
            .unwrap();
        assert_eq!(first, retry);
        assert_eq!(store.list(DAY + 200, ArchiveRetention::Week).len(), 1);
        let originals = fs::read_dir(folder.join("originals")).unwrap().count();
        let previews = fs::read_dir(folder.join("previews")).unwrap().count();
        assert_eq!((originals, previews), (1, 1));
        drop(store);
        let mut reopened = ArchiveStore::open(folder);
        let again = reopened
            .put(
                draft("same-capture", DAY, b"x"),
                DAY + 1,
                ArchiveRetention::Week,
            )
            .unwrap();
        assert_eq!(again.id, first.id);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn pruning_purges_expired_originals_previews_metadata_and_orphans() {
        let root = folder("purge");
        let folder = root.join("private");
        let mut store = ArchiveStore::open(folder.clone());
        let old = store
            .put(draft("old", DAY, b"old"), DAY, ArchiveRetention::Day)
            .unwrap();
        let kept = store
            .put(
                draft("kept", DAY + 12 * 60 * 60 * 1_000, b"new"),
                DAY + 12 * 60 * 60 * 1_000,
                ArchiveRetention::Day,
            )
            .unwrap();
        fs::write(folder.join("originals/orphan.png"), b"orphan").unwrap();
        fs::write(folder.join("previews/orphan.png"), b"orphan").unwrap();
        fs::write(folder.join("staging/partial.tmp"), b"partial").unwrap();
        drop(store);

        let mut store = ArchiveStore::open(folder.clone());
        assert!(!folder.join("originals/orphan.png").exists());
        assert!(!folder.join("previews/orphan.png").exists());
        assert!(!folder.join("staging/partial.tmp").exists());
        let report = store.prune(2 * DAY, ArchiveRetention::Day).unwrap();
        assert_eq!(report.expired, 1);
        assert_eq!(report.remaining, 1);
        assert!(!old.original.exists());
        assert!(!old.thumbnail.exists());
        assert!(kept.original.exists());
        assert!(kept.thumbnail.exists());
        let index = fs::read_to_string(folder.join("index.json")).unwrap();
        assert!(!index.contains("\"old\""));
        assert!(index.contains("\"kept\""));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn count_cap_and_byte_budget_evict_oldest_first_and_report_early_eviction() {
        let root = folder("budget");
        let wide = ArchiveLimits {
            max_entries: 10,
            max_bytes: 10_000,
        };
        let count_folder = root.join("count");
        let mut store = ArchiveStore::open_with_limits(count_folder.clone(), wide);
        let a = store
            .put(draft("a", DAY, b"aaaa"), DAY, ArchiveRetention::Week)
            .unwrap();
        let b = store
            .put(
                draft("b", 2 * DAY, b"bbbb"),
                2 * DAY,
                ArchiveRetention::Week,
            )
            .unwrap();
        let c = store
            .put(
                draft("c", 3 * DAY, b"cccc"),
                3 * DAY,
                ArchiveRetention::Week,
            )
            .unwrap();
        drop(store);

        let mut by_count = ArchiveStore::open_with_limits(
            count_folder.clone(),
            ArchiveLimits {
                max_entries: 2,
                max_bytes: 10_000,
            },
        );
        let report = by_count.prune(3 * DAY, ArchiveRetention::Week).unwrap();
        assert_eq!((report.over_count, report.over_budget), (1, 0));
        assert_eq!(report.remaining, 2);
        assert!(!a.original.exists());
        assert!(b.original.exists() && c.original.exists());
        let d = by_count
            .put(
                draft("d", 4 * DAY, b"dddd"),
                4 * DAY,
                ArchiveRetention::Week,
            )
            .unwrap();
        let listed = by_count.list(4 * DAY, ArchiveRetention::Week);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, d.id);
        assert!(!b.original.exists(), "the oldest row is evicted at the cap");
        assert!(c.original.exists() && d.original.exists());

        let budget_folder = root.join("budget");
        let mut store = ArchiveStore::open_with_limits(budget_folder.clone(), wide);
        let a = store
            .put(draft("a", DAY, b"aaaa"), DAY, ArchiveRetention::Week)
            .unwrap();
        let b = store
            .put(
                draft("b", 2 * DAY, b"bbbb"),
                2 * DAY,
                ArchiveRetention::Week,
            )
            .unwrap();
        let c = store
            .put(
                draft("c", 3 * DAY, b"cccc"),
                3 * DAY,
                ArchiveRetention::Week,
            )
            .unwrap();
        drop(store);
        let kept_bytes: u64 = [&b, &c]
            .into_iter()
            .map(|entry| {
                fs::metadata(&entry.original).unwrap().len()
                    + fs::metadata(&entry.thumbnail).unwrap().len()
            })
            .sum();
        let mut by_budget = ArchiveStore::open_with_limits(
            budget_folder,
            ArchiveLimits {
                max_entries: 10,
                max_bytes: kept_bytes,
            },
        );
        let report = by_budget.prune(3 * DAY, ArchiveRetention::Week).unwrap();
        assert_eq!((report.over_count, report.over_budget), (0, 1));
        assert_eq!(report.remaining, 2);
        assert!(!a.original.exists() && !a.thumbnail.exists());
        assert!(b.original.exists() && c.thumbnail.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn removal_checks_identity_and_changed_files_are_preserved_not_deleted() {
        let root = folder("identity");
        let folder = root.join("private");
        let mut store = ArchiveStore::open(folder.clone());
        let entry = store
            .put(draft("shot", DAY, b"original"), DAY, ArchiveRetention::Week)
            .unwrap();
        fs::write(&entry.original, b"replacement with different identity").unwrap();
        assert_eq!(store.remove(entry.id).unwrap(), ArchiveRemoval::Changed);
        assert_eq!(
            fs::read(&entry.original).unwrap(),
            b"replacement with different identity"
        );
        assert!(entry.thumbnail.exists());
        assert!(
            fs::read_to_string(folder.join("index.json"))
                .unwrap()
                .contains("\"shot\"")
        );

        let cleared = store.clear().unwrap();
        assert_eq!(cleared, 1);
        assert!(!entry.original.exists());
        assert!(!entry.thumbnail.exists());
        let preserved: Vec<_> = fs::read_dir(folder.join("preserved"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(preserved.len(), 1);
        assert_eq!(
            fs::read(&preserved[0]).unwrap(),
            b"replacement with different identity"
        );
        assert!(store.list(DAY, ArchiveRetention::Week).is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn expired_changed_file_is_quarantined_not_deleted() {
        let root = folder("expired-changed");
        let folder = root.join("private");
        let mut store = ArchiveStore::open(folder.clone());
        let entry = store
            .put(draft("shot", DAY, b"original"), DAY, ArchiveRetention::Day)
            .unwrap();
        fs::write(&entry.original, b"changed content that is longer").unwrap();
        let report = store.prune(2 * DAY, ArchiveRetention::Day).unwrap();
        assert_eq!(report.invalid, 1);
        assert!(!entry.original.exists());
        assert!(!entry.thumbnail.exists());
        let preserved: Vec<_> = fs::read_dir(folder.join("preserved"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(preserved.len(), 1);
        assert_eq!(
            fs::read(&preserved[0]).unwrap(),
            b"changed content that is longer"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn clearing_private_history_never_touches_legacy_exports_or_their_index() {
        let root = folder("legacy");
        let legacy_folder = root.join("captures");
        fs::create_dir_all(&legacy_folder).unwrap();
        let exported = root.join("Hex Screenshot.png");
        fs::write(&exported, b"export").unwrap();
        let mut legacy = super::super::CaptureStore::open(legacy_folder.clone());
        let legacy_id = legacy
            .record(
                super::super::CaptureDraft {
                    kind: super::super::CaptureKind::Shot,
                    file: exported.clone(),
                    size: [1, 1],
                    duration_ms: 0,
                    words: String::new(),
                    timed: Vec::new(),
                    thumbnail_png: b"legacy-thumb".to_vec(),
                },
                DAY,
            )
            .unwrap();
        let mut archive = ArchiveStore::open(legacy_folder.join("private"));
        let private = archive
            .put(
                draft("private", DAY, b"private"),
                DAY,
                ArchiveRetention::Week,
            )
            .unwrap();
        assert_eq!(archive.clear().unwrap(), 1);
        assert!(!private.original.exists());
        assert!(!private.thumbnail.exists());
        assert!(exported.exists());
        assert!(legacy_folder.join("index.json").exists());
        assert!(legacy.thumbnail(legacy_id).exists());
        let reloaded = super::super::CaptureStore::open(legacy_folder);
        assert_eq!(reloaded.list("", DAY + 1)[0].id, legacy_id);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(all(target_os = "macos", hex_capture))]
    #[test]
    fn guarded_private_removal_checks_gate_days_retention_and_exact_identity() {
        let root = folder("guarded-removal");
        let mut store = ArchiveStore::open(root.join("private"));
        let at = 10 * DAY;
        let entry = store
            .put(draft("guarded", at, b"one"), at, ArchiveRetention::Week)
            .unwrap();
        let stamp = super::super::regular_file_stamp(&entry.original).unwrap();
        let current = super::super::recordings::RecordingTarget {
            id: entry.id,
            at_ms: at,
            file: &entry.original,
            stamp,
        };

        assert!(
            !guarded_private_remove(&mut store, &current, 7, None, at + DAY).unwrap(),
            "Lab or opt-in off"
        );
        assert!(
            !guarded_private_remove(&mut store, &current, 7, Some(30), at + DAY).unwrap(),
            "retention changed while removal was pending"
        );
        let wrong_time = super::super::recordings::RecordingTarget {
            at_ms: at + 1,
            ..current
        };
        assert!(
            !guarded_private_remove(&mut store, &wrong_time, 7, Some(7), at + DAY).unwrap(),
            "timestamp mismatch"
        );
        assert!(
            !guarded_private_remove(&mut store, &current, 7, Some(7), at + 8 * DAY).unwrap(),
            "expired under the expected retention"
        );
        let stale_stamp = super::super::recordings::RecordingStamp {
            bytes: stamp.bytes + 1,
            ..stamp
        };
        let stale = super::super::recordings::RecordingTarget {
            stamp: stale_stamp,
            ..current
        };
        assert!(
            !guarded_private_remove(&mut store, &stale, 7, Some(7), at + DAY).unwrap(),
            "identity mismatch"
        );
        assert_eq!(store.list(at + DAY, ArchiveRetention::Week).len(), 1);
        assert!(entry.original.is_file());

        assert!(guarded_private_remove(&mut store, &current, 7, Some(7), at + DAY).unwrap());
        assert!(store.list(at + DAY, ArchiveRetention::Week).is_empty());
        assert!(!entry.original.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn opening_pruning_clearing_and_removing_an_empty_archive_create_nothing() {
        let root = folder("empty");
        let folder = root.join("missing").join("private");
        let mut store = ArchiveStore::open(folder.clone());
        assert!(store.list(DAY, ArchiveRetention::Week).is_empty());
        assert_eq!(store.remove(1).unwrap(), ArchiveRemoval::NotFound);
        assert_eq!(
            store.prune(DAY, ArchiveRetention::Week).unwrap().remaining,
            0
        );
        assert_eq!(store.clear().unwrap(), 0);
        assert!(!folder.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_failed_index_write_keeps_existing_entries_and_cleans_new_files() {
        let root = folder("write-fails");
        let folder = root.join("private");
        let mut store = ArchiveStore::open(folder.clone());
        let first = store
            .put(draft("first", DAY, b"one"), DAY, ArchiveRetention::Week)
            .unwrap();
        let index = folder.join("index.json");
        fs::remove_file(&index).unwrap();
        fs::create_dir(&index).unwrap();
        let error = store.put(
            draft("second", DAY + 1, b"two"),
            DAY + 1,
            ArchiveRetention::Week,
        );
        assert!(
            error.is_err(),
            "a directory cannot be replaced by the index"
        );
        let listed = store.list(DAY + 1, ArchiveRetention::Week);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, first.id);
        assert_eq!(
            fs::read(&first.original).unwrap(),
            draft("first", DAY, b"one").original
        );
        let originals = fs::read_dir(folder.join("originals")).unwrap().count();
        let previews = fs::read_dir(folder.join("previews")).unwrap().count();
        assert_eq!((originals, previews), (1, 1));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn corrupt_private_index_is_kept_aside_without_sweeping_originals() {
        let root = folder("corrupt");
        let folder = root.join("private");
        fs::create_dir_all(folder.join("originals")).unwrap();
        fs::write(folder.join("index.json"), b"{not json").unwrap();
        fs::write(folder.join("originals/1.png"), b"maybe-recoverable").unwrap();
        let store = ArchiveStore::open(folder.clone());
        assert!(store.list(DAY, ArchiveRetention::Week).is_empty());
        assert!(folder.join("index.json.corrupt").exists());
        assert_eq!(
            fs::read(folder.join("originals/1.png")).unwrap(),
            b"maybe-recoverable"
        );
        let _ = fs::remove_dir_all(root);
    }

    static RECORDING_POLICY_TEST: Mutex<()> = Mutex::new(());

    struct PolicyReset;

    impl Drop for PolicyReset {
        fn drop(&mut self) {
            configure_recording_policy(false, DEFAULT_ARCHIVE_DAYS);
            *policy_lock() = ArchivePolicy::default();
            crate::labs::apply(&crate::app_settings::LabsSettings::default());
        }
    }

    fn recording_draft(
        root: &std::path::Path,
        id: &str,
        at_ms: u64,
    ) -> (RecordingSourceDraft, PathBuf) {
        let movie = root.join(format!("{id}.mp4"));
        fs::write(&movie, b"movie").unwrap();
        let mic = root.join(format!("{id}-mic.wav"));
        fs::write(&mic, b"mic").unwrap();
        let draft = RecordingSourceDraft {
            capture_id: id.into(),
            history_key: format!("legacy-{id}"),
            at_ms,
            movie: RecordingIdentity::read(&movie).unwrap(),
            files: vec![RecordingSourceInput {
                path: mic,
                kind: RecordingSourceKind::Mic,
                offset_ms: -120,
            }],
        };
        (draft, movie)
    }

    #[test]
    fn recording_policy_is_separate_and_disable_beats_put_and_clears_audio() {
        let _lock = RECORDING_POLICY_TEST
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let _reset = PolicyReset;
        configure_recording_policy(true, ArchiveRetention::Week.days());
        let root = folder("recording-policy");
        let private = root.join("private");
        let mut store = RecordingSourceStore::open(private);
        let (draft, movie) = recording_draft(&root, "rec-policy", DAY);
        let histories = HashMap::from([(draft.history_key.clone(), movie.clone())]);
        let movie_identity = draft.movie;
        let access = put_recording_store(&mut store, draft, DAY, Some(&histories))
            .unwrap()
            .unwrap();
        let files: Vec<_> = access.files.iter().map(|file| file.path.clone()).collect();
        drop(access);
        assert!(
            open_recording_store(&mut store, movie_identity, DAY, Some(&histories))
                .unwrap()
                .is_some()
        );
        configure_recording_policy(false, ArchiveRetention::Week.days());
        let (second, second_movie) = recording_draft(&root, "rec-policy-second", DAY);
        let second_histories = HashMap::from([(second.history_key.clone(), second_movie.clone())]);
        assert!(
            put_recording_store(&mut store, second, DAY, Some(&second_histories))
                .unwrap()
                .is_none()
        );
        assert!(
            open_recording_store(&mut store, movie_identity, DAY, Some(&histories))
                .unwrap()
                .is_none()
        );
        prune_recording_store(&mut store, DAY, Some(&histories)).unwrap();
        assert!(files.iter().all(|file| !file.exists()));
        assert!(movie.is_file(), "user export is untouched");
        assert!(second_movie.is_file(), "user export is untouched");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn recording_policy_follows_still_history_configure_and_capture_lab() {
        let _lock = RECORDING_POLICY_TEST
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let _reset = PolicyReset;
        archive_configure(true, 3);
        assert!(archive_policy().enabled);
        assert_eq!(archive_policy().days, 3);
        assert!(
            !recording_policy().enabled,
            "the capture lab off keeps recording history off"
        );
        crate::labs::apply(&crate::app_settings::LabsSettings {
            capture: true,
            ..Default::default()
        });
        archive_configure(true, 3);
        assert_eq!(
            recording_policy().enabled,
            cfg!(all(target_os = "macos", hex_capture))
        );
        archive_configure(false, 7);
        assert!(!archive_policy().enabled);
        assert_eq!(archive_policy().days, 7);
        assert!(!recording_policy().enabled);
    }
}
