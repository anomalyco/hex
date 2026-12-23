//! Who owns a capture's file, and how long it lives.
//!
//! User exports live in the screenshots folder and are never deleted here.
//! Private temporary files (Save off, Copy file or quick access or Pin) live
//! under an owner-only directory in Application Support, one directory per
//! artifact, and are removed when their last lease drops. A clipboard hold is
//! just another lease: it survives asset handoffs and manual card copies, is
//! released when the pasteboard's change count moves, and is reconciled
//! against the current pasteboard at startup.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use objc2_app_kit::NSPasteboard;
use objc2_foundation::{NSString, NSURL};

use super::save;

/// Stable identity passed through clipboard, card, history, editor and pin.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ArtifactId(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArtifactKind {
    Still,
    Recording,
}

impl ArtifactKind {
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Still => "still",
            Self::Recording => "recording",
        }
    }
}

impl ArtifactId {
    pub(crate) fn generate(kind: ArtifactKind) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis());
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let prefix = match kind {
            ArtifactKind::Still => "shot",
            ArtifactKind::Recording => "rec",
        };
        Self(format!("{prefix}-{ms}-{}-{n}", std::process::id()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    fn kind(&self) -> ArtifactKind {
        if self.0.starts_with("rec-") {
            ArtifactKind::Recording
        } else {
            ArtifactKind::Still
        }
    }
}

impl std::fmt::Display for ArtifactId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Identity of a specific file, not merely a path. Replacing the path with a
/// directory, symlink or another file never matches. Leaves out ctime: macOS
/// bumps it when it tags files with xattrs after they are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileIdentity {
    dev: u64,
    ino: u64,
    len: u64,
    created: Option<std::time::SystemTime>,
    modified: Option<std::time::SystemTime>,
}

impl FileIdentity {
    pub(crate) fn read(path: &Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::symlink_metadata(path).ok()?;
        if !meta.file_type().is_file() {
            return None;
        }
        Some(Self {
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.len(),
            created: meta.created().ok(),
            modified: meta.modified().ok(),
        })
    }

    pub(crate) fn matches(self, path: &Path) -> bool {
        Self::read(path) == Some(self)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ArtifactFile {
    pub(crate) id: ArtifactId,
    pub(crate) kind: ArtifactKind,
    pub(crate) path: PathBuf,
    pub(crate) identity: Option<FileIdentity>,
}

impl ArtifactFile {
    #[cfg(test)]
    pub(crate) fn identity_matches(&self) -> bool {
        self.identity
            .is_some_and(|identity| identity.matches(&self.path))
    }
}

#[derive(Debug)]
struct LeaseInner {
    file: ArtifactFile,
    temp_root: Option<PathBuf>,
}

impl Drop for LeaseInner {
    fn drop(&mut self) {
        if let Some(root) = &self.temp_root {
            remove_temp_artifact(root, &self.file);
        }
    }
}

/// A cloneable claim on a file. Clones share one lifetime; the temporary
/// directory is removed when the last clone drops and no clipboard hold or
/// other lease remains.
#[derive(Clone, Debug)]
pub(crate) struct FileLease {
    inner: Arc<LeaseInner>,
}

impl FileLease {
    fn new(file: ArtifactFile, temp_root: Option<PathBuf>) -> Self {
        Self {
            inner: Arc::new(LeaseInner { file, temp_root }),
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.inner.file.path
    }

    pub(crate) fn id(&self) -> &ArtifactId {
        &self.inner.file.id
    }

    #[cfg(test)]
    pub(crate) fn identity_ok(&self) -> bool {
        self.inner.file.identity_matches()
    }

    pub(crate) fn into_guard(self) -> Arc<dyn Send + Sync> {
        self.inner
    }
}

fn remove_temp_artifact(root: &Path, file: &ArtifactFile) {
    let dir = root.join(file.id.as_str());
    if file.path.parent() != Some(dir.as_path()) {
        return;
    }
    let Ok(meta) = fs::symlink_metadata(&dir) else {
        return;
    };
    if !meta.file_type().is_dir() || meta.file_type().is_symlink() {
        return;
    }
    if file.path.exists()
        && file
            .identity
            .is_some_and(|identity| !identity.matches(&file.path))
    {
        // Somebody replaced our file at this path; leave it for a later
        // reconciliation rather than deleting an unknown file.
        return;
    }
    if fs::remove_dir_all(&dir).is_err() {
        tracing::warn!(
            code = "temp_remove_failed",
            "could not remove private screenshot temporary"
        );
    }
}

/// What the system pasteboard currently references. Used for clipboard
/// lifetime reconciliation without reading pixel or text data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ClipboardSnapshot {
    pub(crate) change_count: i64,
    pub(crate) file_urls: Vec<PathBuf>,
}

impl ClipboardSnapshot {
    pub(crate) fn read(board: &NSPasteboard) -> Self {
        let mut file_urls = Vec::new();
        let file_url_type = NSString::from_str("public.file-url");
        if let Some(items) = board.pasteboardItems() {
            for item in items.iter() {
                let Some(value) = item.stringForType(&file_url_type) else {
                    continue;
                };
                let Some(url) = NSURL::URLWithString(&value) else {
                    continue;
                };
                let Some(url) = url.filePathURL() else {
                    continue;
                };
                let Some(path) = url.path() else {
                    continue;
                };
                let path = PathBuf::from(path.to_string());
                if !file_urls.contains(&path) {
                    file_urls.push(path);
                }
            }
        }
        Self {
            change_count: board.changeCount() as i64,
            file_urls,
        }
    }
}

struct ClipboardHold {
    change_count: i64,
    lease: FileLease,
}

#[derive(Default)]
struct TempState {
    /// Directory path -> live lease. Weak: the lease owns the removals.
    active: HashMap<PathBuf, Weak<LeaseInner>>,
    /// Directories reserved by a producer before its lease exists. Weak:
    /// pruning must never remove a path a producer is still writing.
    reserved: HashMap<PathBuf, Weak<()>>,
    clipboard: Vec<ClipboardHold>,
}

/// Owner-only storage for private screenshot temporaries.
pub(crate) struct TempStore {
    root: PathBuf,
    state: Mutex<TempState>,
}

/// A reserved artifact directory whose file the producer is about to write.
/// If writing fails before `ReservedTemp::finish`, dropping this removes
/// the partial directory.
pub(crate) struct ReservedTemp {
    id: ArtifactId,
    dir: PathBuf,
    _token: Arc<()>,
    done: bool,
}

impl ReservedTemp {
    pub(crate) fn path(&self, file_name: &str) -> io::Result<PathBuf> {
        validate_component(file_name)?;
        Ok(self.dir.join(file_name))
    }

    pub(crate) fn finish(
        mut self,
        store: &TempStore,
        kind: ArtifactKind,
        file_name: &str,
    ) -> io::Result<(ArtifactFile, FileLease)> {
        validate_component(file_name)?;
        let path = self.dir.join(file_name);
        save::restrict_to_owner(&path)?;
        let identity = FileIdentity::read(&path).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("temporary capture was not written: {}", path.display()),
            )
        })?;
        let file = ArtifactFile {
            id: self.id.clone(),
            kind,
            path,
            identity: Some(identity),
        };
        let lease = FileLease::new(file.clone(), Some(store.root.clone()));
        store.register_finished(&self.dir, &lease);
        self.done = true;
        Ok((file, lease))
    }
}

impl Drop for ReservedTemp {
    fn drop(&mut self) {
        if !self.done {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

impl TempStore {
    pub(crate) fn open(root: PathBuf) -> io::Result<Self> {
        crate::app_paths::create_private_dir(&root)?;
        let root = fs::canonicalize(&root).unwrap_or(root);
        Ok(Self {
            root,
            state: Mutex::new(TempState::default()),
        })
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    fn lock(&self) -> MutexGuard<'_, TempState> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn register_finished(&self, dir: &Path, lease: &FileLease) {
        let mut state = self.lock();
        state.reserved.remove(dir);
        state
            .active
            .insert(dir.to_path_buf(), Arc::downgrade(&lease.inner));
    }

    /// Creates one owner-only artifact directory and a fresh file from
    /// `bytes`. Still files carry Quick Look's screenshot flag; movies do not.
    pub(crate) fn write(
        &self,
        id: &ArtifactId,
        kind: ArtifactKind,
        file_name: &str,
        bytes: &[u8],
        screenshot: bool,
    ) -> io::Result<(ArtifactFile, FileLease)> {
        validate_component(id.as_str())?;
        let slot = self.reserve(id)?;
        let path = slot.path(file_name)?;
        save::write_private(&path, bytes, screenshot)?;
        slot.finish(self, kind, file_name)
    }

    /// Reserves an artifact directory for a movie producer to write into.
    pub(crate) fn reserve(&self, id: &ArtifactId) -> io::Result<ReservedTemp> {
        validate_component(id.as_str())?;
        let dir = self.root.join(id.as_str());
        crate::app_paths::create_private_dir(&dir)?;
        let token = Arc::new(());
        let mut state = self.lock();
        state.reserved.insert(dir.clone(), Arc::downgrade(&token));
        drop(state);
        Ok(ReservedTemp {
            id: id.clone(),
            dir,
            _token: token,
            done: false,
        })
    }

    /// Re-acquires a lease on an existing file inside this store's root.
    /// Reuses the live shared lease when one exists, so an old card and the
    /// clipboard hold cannot each remove the same directory.
    pub(crate) fn lease_existing(&self, path: &Path) -> Option<FileLease> {
        let mut state = self.lock();
        self.lease_existing_locked(&mut state, path)
    }

    fn lease_existing_locked(&self, state: &mut TempState, path: &Path) -> Option<FileLease> {
        let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let dir = self.temp_dir_for(&path)?;
        if let Some(weak) = state.active.get(&dir)
            && let Some(inner) = weak.upgrade()
            && inner.file.path == path
        {
            return Some(FileLease { inner });
        }
        let identity = FileIdentity::read(&path)?;
        let name = dir.file_name()?.to_str()?;
        let id = ArtifactId(name.to_owned());
        let file = ArtifactFile {
            id: id.clone(),
            kind: id.kind(),
            path,
            identity: Some(identity),
        };
        let lease = FileLease::new(file, Some(self.root.clone()));
        state.active.insert(dir, Arc::downgrade(&lease.inner));
        Some(lease)
    }

    fn temp_dir_for(&self, path: &Path) -> Option<PathBuf> {
        let dir = path.parent()?;
        let dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        if dir == self.root || !dir.starts_with(&self.root) {
            return None;
        }
        if dir.parent() != Some(self.root.as_path()) {
            return None;
        }
        let name = dir.file_name()?.to_str()?;
        is_artifact_dir_name(name).then_some(dir)
    }

    /// Makes `lease` the current clipboard reference, replacing and
    /// releasing the previous one. A new pasteboard write moves the change
    /// count, so the old temporary is no longer referenced.
    pub(crate) fn hold_clipboard(&self, lease: FileLease, change_count: i64) {
        let mut state = self.lock();
        state.clipboard = vec![ClipboardHold {
            change_count,
            lease,
        }];
    }

    /// A clipboard manager can republish the same file URL. Keep it alive
    /// until a newer snapshot no longer references it. A delayed snapshot
    /// must also leave a more recent copy alone.
    pub(crate) fn reconcile_clipboard(&self, snapshot: &ClipboardSnapshot) -> bool {
        let mut state = self.lock();
        let before = state.clipboard.len();
        state.clipboard.retain(|hold| {
            hold.change_count > snapshot.change_count
                || snapshot
                    .file_urls
                    .iter()
                    .any(|url| same_file(url, hold.lease.path()))
        });
        let dropped = state.clipboard.len() != before;
        if dropped {
            let _ = self.prune_locked(&mut state);
        }
        !state.clipboard.is_empty()
    }

    /// Reconciles only the artifact directories that existed before startup
    /// scanned the root. A clipboard reference inside one of those entries is
    /// adopted unless a live hold already exists; live leases, live holds and
    /// newly reserved paths are never removed. Holds are never cleared, so a
    /// capture that completed while this worker was waking keeps its claim.
    pub(crate) fn reconcile_startup_entries(
        &self,
        snapshot: &ClipboardSnapshot,
        preexisting: &[String],
    ) -> usize {
        let mut state = self.lock();
        if state.clipboard.is_empty() {
            let mut seen = HashSet::new();
            for url in &snapshot.file_urls {
                let Some(dir) = self.temp_dir_for(url) else {
                    continue;
                };
                let Some(name) = dir.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                if !preexisting.iter().any(|entry| entry == name) || !seen.insert(dir) {
                    continue;
                }
                if let Some(lease) = self.lease_existing_locked(&mut state, url) {
                    state.clipboard.push(ClipboardHold {
                        change_count: snapshot.change_count,
                        lease,
                    });
                }
            }
        }
        self.prune_names_locked(&mut state, preexisting)
    }

    /// Removes only the named temporary artifact directories that no live
    /// lease, reservation or clipboard hold references.
    fn prune_names_locked(&self, state: &mut TempState, names: &[String]) -> usize {
        let mut keep = HashSet::new();
        state.active.retain(|dir, weak| {
            if weak.upgrade().is_some() {
                keep.insert(dir.clone());
                true
            } else {
                false
            }
        });
        state.reserved.retain(|dir, weak| {
            if weak.upgrade().is_some() {
                keep.insert(dir.clone());
                true
            } else {
                false
            }
        });
        for hold in &state.clipboard {
            keep.insert(self.root.join(hold.lease.id().as_str()));
        }
        let mut removed = 0;
        for name in names {
            if !is_artifact_dir_name(name) || validate_component(name).is_err() {
                continue;
            }
            let path = self.root.join(name);
            if keep.contains(&path) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.file_type().is_dir() || meta.file_type().is_symlink() {
                continue;
            }
            match fs::remove_dir_all(&path) {
                Ok(()) => removed += 1,
                Err(_) => {
                    tracing::warn!(
                        code = "temp_prune_failed",
                        "could not remove orphaned screenshot temporary"
                    )
                }
            }
        }
        removed
    }

    fn prune_locked(&self, state: &mut TempState) -> usize {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return 0;
        };
        let names: Vec<String> = entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| is_artifact_dir_name(name))
            .collect();
        self.prune_names_locked(state, &names)
    }

    pub(crate) fn has_clipboard_hold(&self) -> bool {
        !self.lock().clipboard.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn clipboard_hold_paths(&self) -> Vec<PathBuf> {
        self.lock()
            .clipboard
            .iter()
            .map(|hold| hold.lease.path().to_path_buf())
            .collect()
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn validate_component(name: &str) -> io::Result<()> {
    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) if !name.is_empty() && !name.contains('\0') => Ok(()),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "artifact name is not a single path component",
        )),
    }
}

fn is_artifact_dir_name(name: &str) -> bool {
    (name.starts_with("shot-") || name.starts_with("rec-"))
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn temp_root() -> Option<PathBuf> {
    crate::app_paths::support_dir()
        .ok()
        .map(|support| support.join("screenshots").join("tmp"))
}

static TEMP_STORE: OnceLock<Option<TempStore>> = OnceLock::new();

/// The process-wide private temporary store, or None without Application Support.
pub(crate) fn temp_store() -> Option<&'static TempStore> {
    TEMP_STORE
        .get_or_init(|| {
            let root = temp_root()?;
            TempStore::open(root)
                .inspect_err(|_| {
                    tracing::warn!(
                        code = "temp_open_failed",
                        "could not open private screenshot temporaries"
                    )
                })
                .ok()
        })
        .as_ref()
}

pub(crate) fn system_clipboard_snapshot() -> ClipboardSnapshot {
    ClipboardSnapshot::read(&NSPasteboard::generalPasteboard())
}

static WATCHING: AtomicBool = AtomicBool::new(false);

/// Watches the pasteboard's change count while a temporary is referenced by
/// the clipboard. The thread parks when the last hold is released.
pub(crate) fn ensure_clipboard_watcher() {
    if WATCHING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("hex-screenshot-clipboard".into())
        .spawn(|| {
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let Some(store) = temp_store() else {
                    break;
                };
                if !store.has_clipboard_hold() {
                    break;
                }
                let snapshot = system_clipboard_snapshot();
                store.reconcile_clipboard(&snapshot);
            }
            WATCHING.store(false, Ordering::Release);
            if temp_store().is_some_and(TempStore::has_clipboard_hold) {
                ensure_clipboard_watcher();
            }
        });
    if spawned.is_err() {
        WATCHING.store(false, Ordering::Release);
        tracing::warn!(
            code = "clipboard_watch_failed",
            "could not start screenshot clipboard watcher"
        );
    }
}

/// The artifact directories already on disk before startup reconciliation.
/// Reads only; never creates the temporary root and never touches the
/// pasteboard. An empty result means startup does no work at all.
fn preexisting_entries(root: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !is_artifact_dir_name(&name) {
                return None;
            }
            let meta = fs::symlink_metadata(entry.path()).ok()?;
            (meta.file_type().is_dir() && !meta.file_type().is_symlink()).then_some(name)
        })
        .collect();
    names.sort();
    names
}

/// Startup reconciliation for private temporaries. Returns immediately
/// without reading the clipboard, creating the temporary root or starting a
/// worker unless artifact directories from an earlier run already exist. The
/// worker reconciles only that preexisting list.
pub(crate) fn reconcile_startup() {
    let Some(root) = temp_root() else {
        return;
    };
    let entries = preexisting_entries(&root);
    if entries.is_empty() {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("hex-screenshot-reconcile".into())
        .spawn(move || {
            let Some(store) = temp_store() else {
                return;
            };
            let canonical = fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
            if store.root() != canonical {
                return;
            }
            let snapshot = system_clipboard_snapshot();
            let removed = store.reconcile_startup_entries(&snapshot, &entries);
            if store.has_clipboard_hold() {
                ensure_clipboard_watcher();
            }
            if removed > 0 || store.has_clipboard_hold() {
                tracing::info!(removed, "reconciled private screenshot temporaries");
            }
        });
    if spawned.is_err() {
        tracing::warn!(
            code = "reconcile_spawn_failed",
            "could not start private screenshot reconciliation"
        );
    }
}

/// After a successful clipboard copy of `path`, keep it alive if it is one
/// of our private temporaries. Called by save::copy_saved for manual card
/// copies too, since those release their card lease before the clipboard can
/// be pasted.
pub(crate) fn retain_copied_temp(path: &Path) {
    let Some(store) = temp_store() else {
        return;
    };
    let Some(lease) = store.lease_existing(path) else {
        return;
    };
    let change_count = clipboard_change_count();
    store.hold_clipboard(lease, change_count);
    ensure_clipboard_watcher();
}

/// The clipboard change count on the general pasteboard.
pub(crate) fn clipboard_change_count() -> i64 {
    NSPasteboard::generalPasteboard().changeCount() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    static NEXT_TEST: AtomicU64 = AtomicU64::new(0);

    fn store(name: &str) -> (TempStore, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "hex-artifact-{name}-{}-{}",
            std::process::id(),
            NEXT_TEST.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        let store = TempStore::open(root.clone()).unwrap();
        let root = store.root().to_path_buf();
        (store, root)
    }

    #[test]
    fn temp_files_are_owner_only_and_removed_when_the_last_lease_drops() {
        use std::os::unix::fs::PermissionsExt;
        let (store, root) = store("owner");
        let id = ArtifactId::generate(ArtifactKind::Still);
        let (file, lease) = store
            .write(
                &id,
                ArtifactKind::Still,
                "Hex Screenshot.png",
                b"pixels",
                true,
            )
            .unwrap();
        assert_eq!(lease.path(), file.path);
        assert!(lease.identity_ok());
        assert_eq!(fs::read(&file.path).unwrap(), b"pixels");
        let dir_mode = fs::metadata(file.path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        let file_mode = fs::metadata(&file.path).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
        assert!(file.path.starts_with(&root));

        let clone = lease.clone();
        drop(lease);
        assert!(file.path.exists(), "a clone still owns the file");
        drop(clone);
        assert!(!file.path.exists(), "the last lease removed it");
        assert!(!file.path.parent().unwrap().exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_reserved_but_unfinished_movie_directory_is_cleaned_on_drop() {
        let (store, _) = store("reserve");
        let id = ArtifactId::generate(ArtifactKind::Recording);
        let path = {
            let slot = store.reserve(&id).unwrap();
            let path = slot.path("Hex Recording.mp4").unwrap();
            fs::write(&path, b"partial").unwrap();
            assert!(path.exists());
            path
        };
        assert!(
            !path.exists(),
            "dropping an unfinished reservation removes the directory"
        );
    }

    #[test]
    fn clipboard_hold_keeps_a_temp_until_the_pasteboard_changes() {
        let (store, _) = store("clipboard");
        let id = ArtifactId::generate(ArtifactKind::Still);
        let (file, lease) = store
            .write(&id, ArtifactKind::Still, "Hex Screenshot.png", b"png", true)
            .unwrap();
        store.hold_clipboard(lease.clone(), 11);
        let snapshot = ClipboardSnapshot {
            change_count: 11,
            file_urls: vec![file.path.clone()],
        };
        assert!(store.reconcile_clipboard(&snapshot));
        drop(lease);
        assert!(file.path.exists(), "clipboard still references the temp");
        for change_count in [10, 12] {
            assert!(store.reconcile_clipboard(&ClipboardSnapshot {
                change_count,
                file_urls: if change_count == 10 {
                    Vec::new()
                } else {
                    vec![file.path.clone()]
                },
            }));
            assert!(file.path.exists());
        }
        let moved = ClipboardSnapshot {
            change_count: 13,
            file_urls: Vec::new(),
        };
        assert!(!store.reconcile_clipboard(&moved));
        assert!(!file.path.exists(), "pasteboard moved on, temp removed");
    }

    #[test]
    fn a_new_clipboard_hold_releases_the_old_temporary() {
        let (store, root) = store("replace");
        let (first, first_lease) = store
            .write(
                &ArtifactId::generate(ArtifactKind::Still),
                ArtifactKind::Still,
                "first.png",
                b"1",
                true,
            )
            .unwrap();
        let (second, second_lease) = store
            .write(
                &ArtifactId::generate(ArtifactKind::Still),
                ArtifactKind::Still,
                "second.png",
                b"2",
                true,
            )
            .unwrap();
        store.hold_clipboard(first_lease.clone(), 20);
        drop(first_lease);
        assert!(first.path.exists());
        store.hold_clipboard(second_lease.clone(), 21);
        drop(second_lease);
        assert!(!first.path.exists(), "old clipboard reference released");
        assert!(second.path.exists());
        assert_eq!(store.clipboard_hold_paths(), vec![second.path.clone()]);
        drop(store);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn restart_reconciliation_keeps_only_current_clipboard_references() {
        let (store, root) = store("restart");
        let (kept, kept_lease) = store
            .write(
                &ArtifactId::generate(ArtifactKind::Still),
                ArtifactKind::Still,
                "kept.png",
                b"keep",
                true,
            )
            .unwrap();
        let (lost, lost_lease) = store
            .write(
                &ArtifactId::generate(ArtifactKind::Still),
                ArtifactKind::Still,
                "lost.png",
                b"lose",
                true,
            )
            .unwrap();
        let kept_path = kept.path.clone();
        let lost_path = lost.path.clone();
        // Simulate a crash before either lease could drop.
        std::mem::forget(kept_lease);
        std::mem::forget(lost_lease);
        drop(store);
        // An interrupted partial directory as well.
        let partial = root.join("rec-crashed");
        crate::app_paths::create_private_dir(&partial).unwrap();
        fs::write(partial.join("partial.mp4"), b"partial").unwrap();

        let restarted = TempStore::open(root.clone()).unwrap();
        let snapshot = ClipboardSnapshot {
            change_count: 44,
            file_urls: vec![kept_path.clone()],
        };
        let preexisting = vec![
            kept.id.as_str().to_owned(),
            lost.id.as_str().to_owned(),
            "rec-crashed".into(),
        ];
        let removed = restarted.reconcile_startup_entries(&snapshot, &preexisting);
        assert_eq!(removed, 2, "lost and interrupted directories removed");
        assert!(kept_path.exists(), "clipboard URL survives restart");
        assert!(!lost_path.exists());
        assert_eq!(restarted.clipboard_hold_paths(), vec![kept_path.clone()]);
        let moved = ClipboardSnapshot {
            change_count: 45,
            file_urls: Vec::new(),
        };
        assert!(!restarted.reconcile_clipboard(&moved));
        assert!(!kept_path.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_replaced_file_is_not_deleted_by_identity_check() {
        let (store, root) = store("identity");
        let (file, lease) = store
            .write(
                &ArtifactId::generate(ArtifactKind::Still),
                ArtifactKind::Still,
                "shot.png",
                b"old",
                true,
            )
            .unwrap();
        fs::remove_file(&file.path).unwrap();
        fs::write(&file.path, b"replacement").unwrap();
        assert!(!file.identity_matches());
        drop(lease);
        assert_eq!(fs::read(&file.path).unwrap(), b"replacement");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn manual_copy_hold_reuses_a_live_lease_and_survives_card_release() {
        let (store, root) = store("manual-copy");
        let (file, card_lease) = store
            .write(
                &ArtifactId::generate(ArtifactKind::Recording),
                ArtifactKind::Recording,
                "movie.mp4",
                b"movie",
                false,
            )
            .unwrap();
        // copy_saved keeps the same shared lease while the card disappears.
        let copied = store.lease_existing(&file.path).unwrap();
        store.hold_clipboard(copied, 31);
        drop(card_lease);
        assert!(file.path.exists(), "clipboard hold keeps the temp movie");
        let moved = ClipboardSnapshot {
            change_count: 32,
            file_urls: Vec::new(),
        };
        assert!(!store.reconcile_clipboard(&moved));
        assert!(!file.path.exists());
        drop(store);
        let _ = fs::remove_dir_all(&root);
    }

    fn raw_temp(root: &Path, id: &ArtifactId, file_name: &str, bytes: &[u8]) -> PathBuf {
        let dir = root.join(id.as_str());
        crate::app_paths::create_private_dir(&dir).unwrap();
        let path = dir.join(file_name);
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn startup_scan_never_creates_the_root_and_ignores_unrelated_entries() {
        let base = std::env::temp_dir().join(format!(
            "hex-artifact-scan-{}-{}",
            std::process::id(),
            NEXT_TEST.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&base);
        assert!(
            preexisting_entries(&base).is_empty(),
            "missing root has no preexisting entries"
        );
        assert!(
            !base.exists(),
            "scanning must not create the temporary root"
        );
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("note.txt"), b"unrelated").unwrap();
        assert!(preexisting_entries(&base).is_empty());
        let id = ArtifactId::generate(ArtifactKind::Still);
        crate::app_paths::create_private_dir(&base.join(id.as_str())).unwrap();
        assert_eq!(preexisting_entries(&base), vec![id.as_str().to_owned()]);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn startup_reconcile_touches_only_preexisting_entries_and_keeps_new_reservations() {
        let (store, root) = store("startup-preexisting");
        let kept_id = ArtifactId::generate(ArtifactKind::Still);
        let lost_id = ArtifactId::generate(ArtifactKind::Still);
        let kept_path = raw_temp(&root, &kept_id, "kept.png", b"keep");
        let lost_path = raw_temp(&root, &lost_id, "lost.png", b"lose");
        let entries = vec![kept_id.as_str().to_owned(), lost_id.as_str().to_owned()];
        // A new reservation exists before the worker runs, but is not in the
        // preexisting list and must survive the prune.
        let reservation = store
            .reserve(&ArtifactId::generate(ArtifactKind::Recording))
            .unwrap();
        let reserved_path = reservation.path("movie.mp4").unwrap();
        fs::write(&reserved_path, b"recording").unwrap();
        let snapshot = ClipboardSnapshot {
            change_count: 50,
            file_urls: vec![kept_path.clone()],
        };
        let removed = store.reconcile_startup_entries(&snapshot, &entries);
        assert_eq!(removed, 1);
        assert!(kept_path.exists());
        assert!(!lost_path.exists());
        assert!(reserved_path.exists(), "newly reserved path untouched");
        assert_eq!(store.clipboard_hold_paths(), vec![kept_path.clone()]);
        drop(reservation);
        assert!(!reserved_path.exists());
        let _ = store.reconcile_clipboard(&ClipboardSnapshot {
            change_count: 51,
            file_urls: Vec::new(),
        });
        assert!(!kept_path.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn startup_reconcile_preserves_a_live_clipboard_hold_and_never_adopts_stale_urls() {
        let (store, root) = store("startup-live-hold");
        let live_id = ArtifactId::generate(ArtifactKind::Recording);
        let stale_id = ArtifactId::generate(ArtifactKind::Still);
        let live_path = raw_temp(&root, &live_id, "movie.mp4", b"live");
        let stale_path = raw_temp(&root, &stale_id, "stale.png", b"stale");
        let lease = store.lease_existing(&live_path).unwrap();
        store.hold_clipboard(lease, 77);
        let entries = vec![live_id.as_str().to_owned(), stale_id.as_str().to_owned()];
        let stale_snapshot = ClipboardSnapshot {
            change_count: 78,
            file_urls: vec![stale_path.clone()],
        };
        let removed = store.reconcile_startup_entries(&stale_snapshot, &entries);
        assert_eq!(removed, 1);
        assert!(live_path.exists(), "live hold wins over clipboard adoption");
        assert!(!stale_path.exists());
        assert_eq!(store.clipboard_hold_paths(), vec![live_path.clone()]);
        let _ = store.reconcile_clipboard(&ClipboardSnapshot {
            change_count: 79,
            file_urls: Vec::new(),
        });
        assert!(!live_path.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn clipboard_prune_does_not_remove_a_newly_reserved_path() {
        let (store, root) = store("reserved-prune");
        let (first, first_lease) = store
            .write(
                &ArtifactId::generate(ArtifactKind::Still),
                ArtifactKind::Still,
                "first.png",
                b"1",
                true,
            )
            .unwrap();
        store.hold_clipboard(first_lease.clone(), 12);
        drop(first_lease);
        let reservation = store
            .reserve(&ArtifactId::generate(ArtifactKind::Recording))
            .unwrap();
        let path = reservation.path("movie.mp4").unwrap();
        fs::write(&path, b"writing").unwrap();
        assert!(!store.reconcile_clipboard(&ClipboardSnapshot {
            change_count: 13,
            file_urls: Vec::new(),
        }));
        assert!(!first.path.exists());
        assert!(path.exists(), "reservation is protected from pruning");
        drop(reservation);
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn clipboard_snapshot_reads_file_urls_from_a_private_pasteboard() {
        let (store, root) = store("snapshot");
        let (file, _lease) = store
            .write(
                &ArtifactId::generate(ArtifactKind::Still),
                ArtifactKind::Still,
                "snapshot.png",
                b"png",
                true,
            )
            .unwrap();
        let board = NSPasteboard::pasteboardWithUniqueName();
        save::copy_file_to(&board, &file.path).unwrap();
        let snapshot = ClipboardSnapshot::read(&board);
        assert!(snapshot.change_count > 0);
        assert_eq!(snapshot.file_urls, vec![file.path.clone()]);
        board.clearContents();
        drop(store);
        let _ = fs::remove_dir_all(&root);
    }
}
